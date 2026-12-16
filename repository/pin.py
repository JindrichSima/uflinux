"""Pin both external callers to a committed, pushed publisher revision."""
import re
import subprocess as sp
from pathlib import Path

repo = Path(__file__).resolve().parents[1]
sha = sp.check_output(['git', 'rev-parse', 'HEAD'], cwd=repo, text=True).strip()
sp.run(['git', 'cat-file', '-e', sha + ':.github/workflows/publish-apk.yml'], cwd=repo, check=True)
for path in ('apps/.github/workflows/build.yml', 'repo-migration/kernel/.github/workflows/site.yml'):
    workflow = repo.parent / path
    text, count = re.subn(r'(?<=publish-apk.yml@)[0-9a-f]{40}|(?<=publisher_sha: ")[0-9a-f]{40}',
                          sha, workflow.read_text())
    if count != 2:
        raise SystemExit('Expected two pins in ' + path)
    workflow.write_text(text)
    print(path, sha)
