"""Run in the worktree root. Instrument a disposable default-dev shell only."""
from collections import Counter
from pathlib import Path
import os, re, shutil, subprocess as sp, sys, tempfile

target = Path(os.environ["CARGO_TARGET_DIR"])
kit = Path(os.environ["KIT"])
source = os.environ["WEBKIT_SOURCE"]
pin = "6468bf53e0a3a1fb364fc0bd894b35dbc50af01b"

def read262(path):
    return sp.check_output(["git", "-C", source, "show", f"{pin}:JSTests/test262/{path}"])

harness = b"\n".join(read262(f"harness/{f}.js") for f in ("sta", "assert"))
cases = [harness+b"\n"+read262(line.split("\t")[3])
         for line in (kit/"backlog.tsv").read_text().splitlines() if line.startswith("04\t")]
cases.extend([
    b"let x=0;" + b"x+=1;"*36000 + b"if(x!==36000)throw x;",
    b"class C{#v=1;get(){return this.#v}} let c=new C(); let n=0;"
    b"for(let i=0;i<10;i++){n+=c.get()} if(n!==10)throw n;",
])

with tempfile.TemporaryDirectory(dir=target) as directory:
    work = Path(directory)
    for name in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml"):
        shutil.copy(name, work)
    shutil.copytree("src", work/"src")
    (work/"tests").symlink_to(Path("tests").resolve(), target_is_directory=True)
    def insert(file, marker, code):
        path = work/"src"/file
        original = path.read_text()
        assert original.count(marker) == 1
        path.write_text(original.replace(marker, code))
    insert("interpreter.rs", "let opcode = inst.opcode().name;", '''
        let opcode = inst.opcode().name;
        eprintln!("dispatch {} {:?}", inst.opcode().id, inst.width());''')
    insert("emitter.rs", "Ok(self.code)", '''
        for i in crate::bytecode::instructions(&self.code.bytes) {
            let i = i.unwrap();
            eprintln!("emitted {} {:?}", i.opcode().id, i.width());
        }
        Ok(self.code)''')
    sp.run(["cargo", "build", "--locked", "--bin", "jsc", "--target-dir", str(work/"target")],
           cwd=work, check=True)
    events = Counter()
    for source_bytes in cases:
        file = work/"probe.js"
        file.write_bytes(source_bytes)
        run = sp.run([work/"target/debug/jsc",file],capture_output=True,timeout=30)
        if run.returncode or run.stdout:
            raise RuntimeError((run.returncode,run.stdout[:500],run.stderr[-500:]))
        for line in run.stderr.decode().splitlines():
            event, id_, width = line.split()
            assert event in ("dispatch","emitted")
            events[event,int(id_),width] += 1

ops = re.findall(r"opcode!\((\d+), (op_\w+), (\d+)",Path("src/bytecode/schema.rs").read_text())
assert len(ops) == 195
widths = ["Narrow","Wide16","Wide32"]
raw = {line.split()[0]: line.split()[1:] for line in Path(sys.argv[1]).read_text().splitlines()}
assert len(raw) == 193
print("id\topcode\tcheckpoints\tround_trip\temit8\temit16\temit32\tdispatch8\tdispatch16\tdispatch32\tscalar8\tscalar16\tscalar32\tstatus")
for id_, name, checkpoints in ops:
    counts = [events[e,int(id_),w] for e in ("emitted","dispatch") for w in widths]
    prefix = name in ("op_wide16","op_wide32")
    status = "prefix" if prefix else "dispatched" if any(counts[3:]) else "emitted only" if any(counts) else "unverified"
    print(id_,name,checkpoints,"prefix" if prefix else "8/16/32",*counts,*(["prefix"]*3 if prefix else raw[id_]),status,sep="\t")
