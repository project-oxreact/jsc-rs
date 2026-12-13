// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::{
    bytecode::decode_at,
    compiler::{Script, compile},
};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

#[test]
fn profile_indices_and_offsets_survive_width_changes() {
    let source = "let n=0;".to_string() + &"n=n+1;".repeat(270) + "n";
    let program = script(&source);
    let profiles = program.arithmetic_profiles();
    assert_eq!(profiles.len(), 270);
    for (index, profile) in profiles.iter().enumerate() {
        let inst = decode_at(&program.bytecode().bytes, profile.offset()).unwrap();
        assert_eq!(inst.opcode().name, "op_add");
        assert_eq!(inst.operands().nth(3).unwrap().raw as usize, index);
        assert_eq!(profile.bits(), 0);
    }
    assert_eq!(program.execute(10_000).unwrap().as_number(), Some(270.0));
    assert!(profiles.iter().all(|p| p.only_int32_operands()));
}

#[test]
fn functions_accumulate_observations_without_sharing_slots() {
    let program = script(
        "function add(a,b){return a+b}
        add(1,2);add('a',2);add(0.25,3);2147483647 + 1",
    );
    let (_, sites) = program.function_arithmetic_profiles().next().unwrap();
    assert_eq!(sites.len(), 1);
    let entry = &program.arithmetic_profiles()[0];
    for _ in 0..2 {
        program.execute(1000).unwrap();
        assert_eq!(sites[0].bits(), (7 << 9) | (1 << 6) | 5);
        assert!(!sites[0].only_int32_operands());
        assert!(entry.only_int32_operands());
        assert_eq!(entry.bits() & 63, 9);
    }
}

#[test]
fn precise_numeric_boundaries_and_throwing_operands() {
    for (expression, flags) in [
        ("0 * -1", 10),
        ("0 / 0", 25),
        ("1 / 0", 25),
        ("2251799813685248 * 1", 17),
        ("-2251799813685248 * 1", 1),
        ("1n + 2n", 32),
        ("'a' + 3", 4),
        ("3 - 1", 0),
        ("3 / 2", 9),
    ] {
        let program = script(expression);
        program.execute_value(100).unwrap();
        assert_eq!(
            program.arithmetic_profiles()[0].bits() & 63,
            flags,
            "{expression}"
        );
    }
    let program = script("1n + 2");
    assert!(program.execute_value(100).is_err());
    assert_eq!(program.arithmetic_profiles()[0].bits(), (4 << 9) | (1 << 6));
}

#[test]
fn unprofiled_operations_do_not_consume_slots() {
    let program = script("3%2;1>>>1;2**4;2===3;3|1;3^1;3&1;2<<1;4>>1");
    program.execute(100).unwrap();
    assert_eq!(program.arithmetic_profiles().len(), 5);
    assert!(
        program
            .arithmetic_profiles()
            .iter()
            .all(|p| p.only_int32_operands())
    );
}

#[test]
fn baseline_lowers_the_profile_at_each_bytecode_site() {
    use jsc_rs::baseline::lower_script;
    let program = script("let x=1,y=2,s='a',t='b'; x*y; x+y; s+t");
    let cold = lower_script(&program).unwrap();
    assert_eq!(cold.len(), 2);
    assert!(cold.iter().all(|plan| plan.profile_snapshot.is_none()));
    program.execute_value(1000).unwrap();
    let warm = lower_script(&program).unwrap();
    for (index, plan) in warm.iter().enumerate() {
        assert_eq!(plan.profile_index as usize, index + 1);
        let site = &program.arithmetic_profiles()[index + 1];
        assert_eq!(plan.offset, site.offset());
        assert_eq!(plan.profile_snapshot.unwrap().bits(), site.bits());
        assert!(plan.emit_profiling);
    }
    assert!(warm[0].fast_path.is_some());
    assert!(warm[1].fast_path.is_none());
    assert!(cold[1].profile_snapshot.is_none());
}
