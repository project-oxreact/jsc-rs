// SPDX-License-Identifier: BSD-3-Clause
//! Bridge the straight-line graph builder and the DFG control-flow and
//! pruned phi plans. Each block is parsed once, in reverse postorder.
//! Temporary moves model register imports and local update data flow.
//! A synthetic return carries branch operands. All bytecode origins and
//! retry sites refer to the actual input stream.
use super::*;
use crate::{
    bytecode::{Value::Register, decode_at},
    compiler::BlockView,
    dfg::{self, CfgBlock},
    emitter::Emitter,
};
use std::ops::Range;

#[derive(Debug, Clone, Copy)]
pub(super) enum Flow {
    Return,
    Jump(usize),
    Branch { yes: usize, no: usize },
}
pub(super) struct Block {
    pub(super) origin: CodeOrigin,
    pub(super) nodes: Range<usize>,
    pub(super) head: Vec<Option<usize>>,
    pub(super) flow: Flow,
}
impl Block {
    pub(super) fn single(count: usize, locals: usize, origin: CodeOrigin) -> Self {
        Self {
            origin,
            nodes: 0..count,
            head: vec![None; locals],
            flow: Flow::Return,
        }
    }
}

/// One parallel edge assignment. B3 in this port has no native Phi
/// opcode. The FTL ABI uses block-local ArgumentReg inputs after the
/// formal arguments. An edge snapshots every source before changing
/// any destination. Do not run this procedure without its edge table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Upsilon {
    pub from: b3::BlockId,
    pub to: b3::BlockId,
    pub source: ValueId,
    pub phi: ValueId,
    pub register: b3::Reg,
    pub rep: Rep,
}
pub(super) struct Incoming {
    pub(super) from: usize,
    pub(super) to: usize,
    pub(super) value: usize,
    pub(super) phi: usize,
}

impl Lowered {
    pub fn transfers(&self, from: b3::BlockId, to: b3::BlockId) -> &[Upsilon] {
        self.edges.get(&(from, to)).map_or(&[], Vec::as_slice)
    }
}

fn order(cfg: &dfg::Cfg) -> Vec<usize> {
    let mut stack = vec![(cfg.entry(), false)];
    let mut seen = vec![false; cfg.len()];
    let mut out = Vec::new();
    while let Some((b, done)) = stack.pop() {
        if done {
            out.push(b)
        } else if !std::mem::replace(&mut seen[b], true) {
            stack.push((b, true));
            for &s in &cfg.blocks[b].successors {
                stack.push((s, false))
            }
        }
    }
    out.reverse();
    out
}

struct Fragment {
    graph: DfgGraph,
    origins: HashMap<usize, (usize, Option<K>)>,
    flow: Flow,
}
fn fragment(view: BlockView<'_>, b: &CfgBlock, ids: &[usize]) -> Result<Fragment, Error> {
    let mut prefix = Emitter::new();
    let import = FIRST + view.parameters() as u32;
    for &slot in &b.live_in {
        prefix
            .emit(
                147,
                &[
                    Register(Vr::Local(slot).offset()),
                    Register((import + slot) as i32),
                ],
            )
            .map_err(|_| Error::InvalidGraph)?;
    }
    let mut code = prefix.finish().map_err(|_| Error::InvalidGraph)?;
    let mut origins = HashMap::new();
    let mut flow = match b.successors.as_slice() {
        [] => Flow::Return,
        [to] => Flow::Jump(ids[*to]),
        // DFG successors are sorted by block number. Reconstruct
        // taken/fallthrough even when the target is a backedge.
        [a, b2] => {
            let next = b.index + 1;
            let taken = if *a == next {
                *b2
            } else if *b2 == next {
                *a
            } else {
                return Err(Error::InvalidGraph);
            };
            Flow::Branch {
                yes: ids[taken],
                no: ids[next],
            }
        }
        _ => return Err(Error::InvalidGraph),
    };
    let mut output = None;
    for &offset in &b.instruction_offsets {
        let ins = decode_at(&view.bytecode().bytes, offset).map_err(|_| Error::InvalidGraph)?;
        let name = ins.opcode().name;
        for operand in ins.operands() {
            if let Register(raw) = operand.value {
                match Vr::from_offset(raw) {
                    Some(Vr::Argument(r)) if (FIRST..import).contains(&r) => (),
                    Some(Vr::Local(r)) if (r as usize) < view.locals() => (),
                    Some(Vr::Constant(_)) => (),
                    _ => return Err(Error::Bytecode(offset, name)),
                }
            }
        }
        match name {
            "op_enter" if offset == 0 => {}
            "op_loop_hint" | "op_nop" => {}
            "op_jmp" if matches!(flow, Flow::Jump(_)) => {}
            "op_jtrue" | "op_jfalse" => {
                let Flow::Branch { yes, no } = flow else {
                    return Err(Error::Bytecode(offset, name));
                };
                if name == "op_jfalse" {
                    flow = Flow::Branch { yes: no, no: yes }
                }
                output = Some(ins.register(0).ok_or(Error::InvalidGraph)?);
            }
            "op_ret" if matches!(flow, Flow::Return) => {
                output = Some(ins.register(0).ok_or(Error::InvalidGraph)?);
            }
            "op_inc" | "op_dec" => {
                // The straight-line builder has no Inc/Dec nodes. Let it
                // track the read and write to the same slot, then replace
                // this definition with checked arithmetic in append().
                let raw = ins.register(0).ok_or(Error::InvalidGraph)?;
                if !matches!(Vr::from_offset(raw), Some(Vr::Local(_))) {
                    return Err(Error::Bytecode(offset, name));
                }
                let mut update = Emitter::new();
                update
                    .emit(147, &[Register(raw), Register(raw)])
                    .map_err(|_| Error::InvalidGraph)?;
                let pc = code.bytes.len();
                let kind = if name == "op_inc" {
                    K::ValueAdd
                } else {
                    K::ValueSub
                };
                origins.insert(pc, (offset, Some(kind)));
                code.bytes
                    .extend(update.finish().map_err(|_| Error::InvalidGraph)?.bytes);
            }
            "op_to_numeric" | "op_mov" | "op_add" | "op_sub" | "op_mul" | "op_div" | "op_mod"
            | "op_negate" | "op_bitand" | "op_bitor" | "op_bitxor" | "op_lshift" | "op_rshift"
            | "op_urshift" | "op_unsigned" | "op_bitnot" | "op_not" | "op_eq" | "op_neq"
            | "op_stricteq" | "op_nstricteq" | "op_less" | "op_lesseq" | "op_greater"
            | "op_greatereq" => {
                if !matches!(
                    ins.register(0).and_then(Vr::from_offset),
                    Some(Vr::Local(_))
                ) {
                    return Err(Error::Bytecode(offset, name));
                }
                origins.insert(code.bytes.len(), (offset, None));
                code.bytes.extend_from_slice(ins.bytes());
            }
            _ => return Err(Error::Bytecode(offset, name)),
        };
    }
    // A jump needs no operand. Its synthetic return reads a distinct
    // register and both the read and that operand are discarded below.
    let dummy = import + view.locals() as u32;
    if output.is_none() != matches!(flow, Flow::Jump(_)) {
        return Err(Error::InvalidGraph);
    }
    let mut end = Emitter::new();
    end.emit(107, &[Register(output.unwrap_or(dummy as i32))])
        .map_err(|_| Error::InvalidGraph)?;
    origins.insert(
        code.bytes.len(),
        (
            *b.instruction_offsets.last().ok_or(Error::InvalidGraph)?,
            None,
        ),
    );
    code.bytes
        .extend(end.finish().map_err(|_| Error::InvalidGraph)?.bytes);
    let body = BlockView::new(
        &code,
        view.constants(),
        view.locals(),
        view.parameters() + view.locals() + 1,
        view.arithmetic_profiles(),
    );
    let graph = dfg::build_graph(&body).map_err(|_| Error::InvalidGraph)?;
    Ok(Fragment {
        graph,
        origins,
        flow,
    })
}

impl Source {
    fn push(&mut self, node: Node, rep: Rep, literal: Option<Scalar>) -> Result<usize, Error> {
        let id = self.nodes.len();
        if id >= MAX_NODES {
            return Err(Error::Limit);
        }
        self.nodes.push(node);
        self.reps.push(rep);
        self.literals.push(literal);
        Ok(id)
    }
    fn append(
        &mut self,
        frag: Fragment,
        pool: &[RuntimeValue],
        mut tail: Vec<Option<usize>>,
    ) -> Result<Vec<Option<usize>>, Error> {
        let mut remap = Vec::new();
        let import = FIRST + self.signature.len() as u32;
        for mut node in frag.graph.nodes {
            let Some(&(offset, update)) = frag.origins.get(&node.origin.offset) else {
                // Every prefix move imports the reaching definition of this local.
                remap.push(match node.def {
                    Some(Vr::Local(r)) => tail[r as usize],
                    _ => None,
                });
                continue;
            };
            node.origin = CodeOrigin::new(offset);
            if node.def == Some(Vr::Argument(import + self.locals as u32)) {
                remap.push(None);
                continue;
            }
            let mut literal_value = None;
            let rep = match (node.kind, node.def) {
                (K::Constant, Some(Vr::Constant(slot))) => {
                    let value = pool
                        .get(slot as usize)
                        .and_then(literal)
                        .ok_or(Error::Representation(self.nodes.len()))?;
                    literal_value = Some(value);
                    value.rep()
                }
                (K::GetArgument, Some(Vr::Argument(r))) if (FIRST..import).contains(&r) => {
                    self.signature[(r - FIRST) as usize]
                }
                (K::Return, None) if matches!(frag.flow, Flow::Jump(_)) => {
                    node.children.clear();
                    Rep::Void
                }
                _ => {
                    let mut inputs = Vec::new();
                    for c in &mut node.children {
                        *c = remap[*c].ok_or(Error::InvalidGraph)?;
                        inputs.push(self.reps[*c]);
                    }
                    // ToNumeric has no visible effects for a proven Number.
                    // Keep the postfix old value distinct and charge the
                    // conversion and the update at their own bytecodes.
                    if node.kind == K::ToNumeric
                        && matches!(inputs.as_slice(), [Rep::Int32 | Rep::Double])
                    {
                        node.kind = K::GetLocal;
                        node.prediction = None;
                    }
                    if let Some(kind) = update {
                        if node.kind != K::GetLocal
                            || !matches!(inputs.as_slice(), [Rep::Int32 | Rep::Double])
                        {
                            return Err(Error::Representation(self.nodes.len()));
                        }
                        let one = self.push(
                            Node {
                                kind: K::Constant,
                                origin: node.origin,
                                children: vec![],
                                def: None,
                                prediction: None,
                            },
                            Rep::Int32,
                            Some(Scalar::Int32(1)),
                        )?;
                        node.kind = kind;
                        node.children.push(one);
                        inputs.push(Rep::Int32);
                    }
                    operation(self.nodes.len(), node.kind, &inputs)?
                }
            };
            let dest = node.def;
            let id = self.push(node, rep, literal_value)?;
            if let Some(Vr::Local(r)) = dest {
                tail[r as usize] = Some(id)
            }
            remap.push(Some(id));
        }
        Ok(tail)
    }
}

/// Compile reachable blocks of an actual bytecode frame. No exception
/// regions or hidden environment operations are part of this ABI.
pub fn lower_block(view: BlockView<'_>) -> Result<Lowered, Error> {
    prepare_block(view, &ACTIVE)?.emit(&ACTIVE)
}
/// Check capabilities and resolve all reaching definitions before
/// emitting any B3 values. Reject unsupported effects and joins.
pub fn prepare_block(view: BlockView<'_>, stop: &AtomicBool) -> Result<Eligible, Error> {
    poll(stop)?;
    if view.parameters() > b3::GPR_COUNT as usize {
        return Err(Error::Limit);
    }
    prepare_typed_block(
        view,
        &[Rep::Int32; b3::GPR_COUNT as usize][..view.parameters()],
        stop,
    )
}
/// Specialize a frame without treating booleans as arithmetic operands.
pub fn prepare_typed_block(
    view: BlockView<'_>,
    signature: &[Rep],
    stop: &AtomicBool,
) -> Result<Eligible, Error> {
    poll(stop)?;
    let locals = view.locals();
    let parameters = view.parameters();
    if locals > MAX_LOCALS
        || parameters > b3::GPR_COUNT as usize
        || view.bytecode().bytes.len() > 8192
        || view.arithmetic_profiles().len() > MAX_NODES
    {
        return Err(Error::Limit);
    }
    if signature.len() != parameters || signature.contains(&Rep::Void) {
        return Err(Error::Signature);
    }
    // Bound CFG construction itself. The DFG liveness pass may need
    // a live set per block before the final block count is known.
    let mut terminals = 0;
    for item in crate::bytecode::instructions(&view.bytecode().bytes) {
        let ins = item.map_err(|_| Error::InvalidGraph)?;
        let name = ins.opcode().name;
        if name == "op_enter" && ins.offset() != 0 {
            return Err(Error::Bytecode(ins.offset(), name));
        }
        if name.starts_with("op_j") || matches!(name, "op_ret" | "op_unreachable") {
            terminals += 1;
            if terminals > 256 {
                return Err(Error::Limit);
            }
        }
    }
    poll(stop)?;
    let cfg = dfg::build_cfg(&view).map_err(Error::Cfg)?;
    if cfg.is_empty() || !cfg.blocks[0].predecessors.is_empty() {
        return Err(Error::InvalidGraph);
    }
    if cfg.len() > 256 {
        return Err(Error::Limit);
    }
    poll(stop)?;
    let dom = dfg::Dominators::new(&cfg).map_err(|_| Error::InvalidGraph)?;
    let defs = dfg::local_def_blocks(&view).map_err(|_| Error::InvalidGraph)?;
    let plan = dfg::plan_phis_live_in(&cfg, &dom, &defs);
    let order = order(&cfg);
    let mut ids = vec![usize::MAX; cfg.len()];
    for (i, &b) in order.iter().enumerate() {
        ids[b] = i
    }
    let mut source = Source {
        nodes: Vec::new(),
        reps: Vec::new(),
        literals: Vec::new(),
        signature: signature.to_vec(),
        locals,
        blocks: Vec::new(),
        incoming: Vec::new(),
        phis: HashMap::new(),
    };
    let mut tails: Vec<Vec<Option<usize>>> = vec![vec![None; locals]; cfg.len()];
    for &index in &order {
        poll(stop)?;
        let b = &cfg.blocks[index];
        let start = source.nodes.len();
        let mut head = vec![None; locals];
        let mut reg = parameters;
        for &slot in &b.live_in {
            let var = slot as usize;
            let value = if plan.phis_for(slot).iter().any(|p| p.block == index) {
                let input = b
                    .predecessors
                    .iter()
                    .find_map(|&pred| tails[pred][var])
                    .ok_or(Error::InvalidGraph)?;
                let id = source.push(
                    Node {
                        kind: K::GetLocal,
                        origin: CodeOrigin::new(b.bytes.start),
                        children: vec![],
                        def: Some(Vr::Local(slot)),
                        prediction: None,
                    },
                    source.reps[input],
                    None,
                )?;
                source
                    .phis
                    .insert(id, b3::Reg::gpr(reg as u8).ok_or(Error::Limit)?);
                reg += 1;
                id
            } else {
                tails
                    .get(dom.idom(index))
                    .and_then(|t| t[var])
                    .ok_or(Error::InvalidGraph)?
            };
            head[var] = Some(value);
        }
        let frag = fragment(view, b, &ids)?;
        let flow = frag.flow;
        tails[index] = source.append(frag, view.constants(), head.clone())?;
        source.blocks.push(Block {
            origin: CodeOrigin::new(b.bytes.start),
            nodes: start..source.nodes.len(),
            head,
            flow,
        });
    }
    // Resolve backedges only after all tails exist. A write in a loop
    // header supersedes its own head phi when computing the outgoing edge.
    for &index in &order {
        poll(stop)?;
        let b = &cfg.blocks[index];
        for &pred in &b.predecessors {
            if ids[pred] == usize::MAX {
                continue;
            }
            for &slot in &b.live_in {
                let var = slot as usize;
                let value = tails[pred][var].ok_or(Error::InvalidGraph)?;
                let phi = source.blocks[ids[index]].head[var].ok_or(Error::InvalidGraph)?;
                if source.phis.contains_key(&phi) && source.blocks[ids[index]].nodes.contains(&phi)
                {
                    source.incoming.push(Incoming {
                        from: ids[pred],
                        to: ids[index],
                        value,
                        phi,
                    });
                } else if value != phi {
                    return Err(Error::InvalidGraph);
                }
            }
        }
    }
    poll(stop)?;
    source.resolve_joins(stop, false)?;
    Ok(Eligible(source))
}

// A loop's first predecessor gives only a provisional representation.
// A widening flows to dependent operations and around backedges. Each
// definition can be queued at most once and the only promotion is I -> D.
impl Source {
    pub(super) fn resolve_joins(&mut self, stop: &AtomicBool, forced: bool) -> Result<(), Error> {
        if !forced
            && self
                .incoming
                .iter()
                .all(|edge| self.reps[edge.value] == self.reps[edge.phi])
        {
            return Ok(());
        }
        let mut users = vec![Vec::new(); self.nodes.len()];
        let mut work = Vec::new();
        for edge in &self.incoming {
            let (from, to) = (self.reps[edge.value], self.reps[edge.phi]);
            if from != to
                && !matches!(
                    (from, to),
                    (Rep::Int32, Rep::Double) | (Rep::Double, Rep::Int32)
                )
            {
                return Err(Error::Representation(edge.phi));
            }
            users[edge.value].push(edge.phi);
        }
        for (id, node) in self.nodes.iter().enumerate() {
            for &child in &node.children {
                users[child].push(id);
            }
            if self.reps[id] == Rep::Double {
                work.push(id)
            }
        }
        while let Some(id) = work.pop() {
            poll(stop)?;
            for &user in &users[id] {
                if self.reps[user] == Rep::Double {
                    continue;
                }
                let n = &self.nodes[user];
                let rep = if self.phis.contains_key(&user) {
                    Rep::Double
                } else {
                    let mut inputs = [Rep::Void; 2];
                    for (r, &child) in inputs.iter_mut().zip(&n.children) {
                        *r = self.reps[child]
                    }
                    operation(user, n.kind, &inputs[..n.children.len()])?
                };
                if rep != self.reps[user] {
                    if self.reps[user] != Rep::Int32 || rep != Rep::Double {
                        return Err(Error::Representation(user));
                    }
                    self.reps[user] = rep;
                    work.push(user);
                }
            }
        }
        Ok(())
    }
}
