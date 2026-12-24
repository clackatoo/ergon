"""Compile and run the Rust examples in docs/. Check that the compiler rejects each misuse.

The examples on one page form one program. Its `rust` blocks are joined in order inside `main`, so a
page can define a type, use it and assert the result. Each `rust,compile_fail,E....` block is added to
the end of that program on its own, and must fail inside its own lines with the stated error.
"""
from pathlib import Path
import json
import re
import subprocess
import tempfile

root = Path(__file__).resolve().parent.parent
# Every misuse the documentation promises that the compiler rejects. None may go missing.
MISUSES = {
    "declaration_is_not_a_plan", "observation_is_not_a_plan", "reuse_approval", "skip_review",
    "submit_twice", "use_preview_after_submit", "wrong_surface", "wrong_target",
}
RUST = ["rustc", "--edition=2024"]


def blocks(page):
    text = page.read_text()
    found = re.findall(r"^```rust(?:,compile_fail,(E[0-9]{4}))?\n(.*?)^```$", text, re.S | re.M)
    if len(found) != len(re.findall(r"```\s*rust", text)):
        raise SystemExit(f"{page.name}: tag each example `rust` or `rust,compile_fail,E....`")
    return found


with tempfile.TemporaryDirectory() as tmp:
    source, program, library = Path(tmp, "page.rs"), Path(tmp, "page"), Path(tmp, "libergon.rlib")
    subprocess.run([*RUST, "--crate-type=rlib", "--crate-name=ergon", str(root / "src/lib.rs"),
                    "-o", str(library)], check=True)

    def build(body):
        """Return the compiler's messages, or None if it built the program."""
        source.write_text("#![allow(dead_code, unused_variables)]\nfn main() {\n" + body + "}\n")
        result = subprocess.run([*RUST, "--extern", f"ergon={library}", "--error-format=json",
                                 str(source), "-o", str(program)], capture_output=True, text=True)
        if result.returncode == 0:
            return None
        return [json.loads(line) for line in result.stderr.splitlines()]

    def fail(what, messages):
        raise SystemExit(f"{what}\n" + "".join(m.get("rendered") or "" for m in messages or []))

    rejected = []
    for page in sorted((root / "docs").glob("*.md")):
        examples = blocks(page)
        positive = "".join(body for error, body in examples if not error)
        if not examples:
            continue
        messages = build(positive)
        if messages is not None:
            fail(f"{page.name}: the examples do not compile", messages)
        if subprocess.run([str(program)]).returncode:
            fail(f"{page.name}: the examples compile, but one of them fails", None)
        print(f"{page.name}: {sum(not error for error, _ in examples)} examples compile and run")

        first = positive.count("\n") + 3
        for error, body in examples:
            if not error:
                continue
            name = re.search(r"fn (\w+)", body)[1]
            messages = build(positive + body)
            if not any(m["level"] == "error" and (m.get("code") or {}).get("code") == error
                       and any(s["is_primary"] and s["line_start"] >= first for s in m["spans"])
                       for m in messages or []):
                fail(f"{page.name}: expected {error} from {name}", messages)
            rejected.append(name)
            print(f"  {name} rejected with {error}")

    if sorted(rejected) != sorted(MISUSES):
        raise SystemExit(f"Expected these rejected misuses: {sorted(MISUSES)}\nFound: {sorted(rejected)}")
