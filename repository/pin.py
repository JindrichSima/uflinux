"""Pin external workflows to a committed, pushed publisher revision."""
import re
import subprocess as sp
from pathlib import Path

repo = Path(__file__).resolve().parents[1]
sha = sp.check_output(['git', 'rev-parse', 'HEAD'], cwd=repo, text=True).strip()
sp.run(['git', 'cat-file', '-e', sha + ':.github/workflows/publish-apk.yml'], cwd=repo, check=True)
for path in ('apps/.github/workflows/build.yml', 'kernel/.github/workflows/site.yml',
             'apps-extra/.github/workflows/build.yml'):
    workflow = repo.parent / path
    text, count = re.subn(r'(?<=publish-apk.yml@)[0-9a-f]{40}', sha, workflow.read_text())
    if count != 1:
        raise SystemExit('Expected one workflow pin in ' + path)
    # Keep the optional override for the deployed implementation, while
    # advancing the fallback used by the apps and kernel workflows.
    text = re.sub(r'(publisher_sha: [^\n]*?["\x27]|\$\{PUBLISHER_SHA:-)[0-9a-f]{40}',
                  lambda match: match[1] + sha, text)
    workflow.write_text(text)
    print(path, sha)
