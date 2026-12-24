"""Compile the proposed signatures and examples. Negative cases must fail at the intended line."""
from pathlib import Path
import json
import re
import subprocess
import tempfile

here = Path(__file__).resolve().parent
design = "\n".join((here.parents[1] / name).read_text()
                   for name in ("ERGON_DESIGN.md", "ERGON_EFFECTS.md"))
blocks = re.findall(r"^```rust(?:,compile_fail,(E[0-9]+))?\n(.*?)^```$", design, re.S | re.M)
assert blocks and any(error for error, _ in blocks)
source = (here / "api.rs").read_text() + "\n".join(body for error, body in blocks if not error)

with tempfile.TemporaryDirectory() as tmp:
    path = Path(tmp) / "contract.rs"

    library = Path(tmp) / "libergon.rlib"
    subprocess.run(["rustc", "--edition=2024", "--crate-type=rlib", "--crate-name=ergon",
                    str(here.parents[1] / "crates/ergon-ops/src/lib.rs"), "-o", str(library)], check=True)

    def check(body="", error=""):
        path.write_text(source + "\n" + body)
        result = subprocess.run(
            ["rustc", "--edition=2024", "--crate-type=lib", "--emit=metadata",
             "--extern", f"ergon={library}", "--error-format=json", "--out-dir", tmp, str(path)],
            capture_output=True, text=True)
        messages = [json.loads(line) for line in result.stderr.splitlines()]
        diagnostics = [m for m in messages if m["level"] == "error" and m.get("code")]
        if not error and result.returncode == 0:
            print("All positive examples type-check")
            return
        if error and result.returncode and any(
            m["code"]["code"] == error and any(
                s["is_primary"] and s["line_start"] > source.count("\n") + 1
                for s in m["spans"]) for m in diagnostics
        ):
            print(f"{body.split('(')[0]} rejected with {error}")
            return
        raise SystemExit(f"Expected {error or 'success'}\n" + "".join(
            m.get("rendered", "") for m in messages))

    check()
    for error, body in blocks:
        if error:
            check(body, error)
