"""Writes city.txt: this repository's files, lines and commit types at HEAD. No subject, author or hash."""
import re, subprocess, sys
def git(*a): return subprocess.run(["git", *a], check=True, capture_output=True).stdout.decode()
root = git("rev-parse", "--show-toplevel").strip()
git_ = lambda *a: git("-C", root, *a)
EMPTY = "4b825dc642cb6eb9a060e54bf8d69288fbee4904"
files = []
for row in git_("diff", "--numstat", "-z", "--no-renames", EMPTY, "HEAD").split("\0"):
    if row:
        added, _, path = row.split("\t", 2)
        n = 0 if added == "-" else int(added)
        files.append((path, n + 1 if n else 0))
at = {p: i for i, (p, _) in enumerate(files)}
TYPE = re.compile(r"^(\w+)(\([^)]*\))?!?:")
FIX = re.compile(r"\b(fix|fixes|fixed|bug|bugfix|hotfix)\b", re.I)
commits = []
for c in git_("log", "--since=12.months", "-n", "20000", "--no-renames", "--root", "--name-only", "-z", "--format=%x01%ct%x09%s", "HEAD").split("\x01")[1:]:
    head, _, rest = c.partition("\0")
    when, _, subject = head.partition("\t")
    t = TYPE.match(subject)
    kind = t[1].lower() if t else "fix" if FIX.search(subject) else "other"
    touched = [str(at[p]) for p in rest.lstrip("\n").split("\0") if p in at]
    if touched: commits.append(f"{when}\t{kind}\t{','.join(touched)}")
# The folders keep the old name (docs/ai/taloplex/rename.md); the page shows the new one: crates/taloplex-core.
shown = [(p.replace("ottospace", "taloplex"), n) for p, n in files]
assert len({p for p, _ in shown}) == len(shown), "two files share a shown path"
open(sys.argv[1], "w").write("\n".join(f"{p}\t{n}" for p, n in shown) + "\n\n" + "\n".join(commits) + "\n")
print(len(files), "files", len(commits), "commits")
