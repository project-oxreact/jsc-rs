// SPDX-License-Identifier: BSD-3-Clause
//! Tagged templates are calls. Preserve the reference while evaluating
//! the template object and each unconverted substitution in source order.

use super::*;

pub(super) fn sites(p: &Program) -> HashMap<ExprId, interpreter::TemplateSite> {
    let mut sites = HashMap::new();
    for expr in &p.expressions {
        if let ExprKind::TaggedTemplate { template, .. } = expr.kind
            && let ExprKind::Template { chunks, .. } = &p.expr(template).kind
        {
            sites.insert(template, interpreter::TemplateSite::new(chunks));
        }
    }
    sites
}

impl Compiler<'_> {
    pub(super) fn tagged_template(
        &mut self,
        p: &Program,
        tag: ExprId,
        template: ExprId,
        depth: u16,
        call: (usize, usize),
    ) -> Result<i32> {
        let ExprKind::Template { substitutions, .. } = &p.expr(template).kind else {
            unreachable!("tagged template syntax")
        };
        let (target, receiver) = self.tag_reference(p, tag, depth)?;
        let index = self.templates.len();
        self.templates
            .push(self.argument_references.templates[&template].clone());
        let object = self.emit_call(Callee::Template(index), &[], call, false)?;
        let mut args = Vec::with_capacity(substitutions.len() + 1);
        args.push(object);
        for &id in substitutions {
            args.push(self.expr(p, id, depth)?);
        }
        self.emit_call_with_receiver(Callee::Register(target), &args, call, false, receiver)
    }

    fn tag_reference(
        &mut self,
        p: &Program,
        tag: ExprId,
        depth: u16,
    ) -> Result<(i32, Option<i32>)> {
        // A tag resolved through a with environment receives that object.
        // Resolve both parts before a substitution can change the binding.
        if let ExprKind::Identifier(name) = &p.expr(tag).kind
            && self.has_with(name)
        {
            return self.identifier_call(name, p.expr(tag).span.start.offset);
        }
        let (member, grouped_chain) = match p.expr(tag).kind {
            ExprKind::OptionalChain(inner) => (inner, true),
            _ => (tag, false),
        };
        let ExprKind::Member {
            object, property, ..
        } = &p.expr(member).kind
        else {
            return Ok((self.expr(p, tag, depth)?, None));
        };
        if matches!(p.expr(*object).kind, ExprKind::Super) {
            let (receiver, value, _) =
                self.super_member(p, property, p.expr(member).span.start.offset, depth)?;
            return Ok((value, Some(receiver)));
        }
        // Parentheses terminate optional short-circuiting but retain
        // a successful property reference. A miss still evaluates all
        // substitutions before the call throws for undefined.
        let boundary = grouped_chain.then(|| {
            let short = self.out.new_label();
            (short, self.optional_target.replace(short))
        });
        let (base, mut key) = self.member(p, member, depth)?;
        if matches!(property, parser::Property::Computed(_)) {
            key = self.assignment_key(base, key)?;
        }
        let target = self.read_member(p, member, (base, key))?;
        if let Some((short, outer)) = boundary {
            self.optional_target = outer;
            let done = self.out.new_label();
            self.out.branch(opcode("op_jmp"), &[], done)?;
            self.out.bind(short)?;
            let missing = self.constant(Word::UNDEFINED)?;
            self.mov(target, missing)?;
            self.out.bind(done)?;
        }
        Ok((target, Some(base)))
    }
}
