from pathlib import Path
import re

root = Path(__file__).resolve().parent.parent
ui = root / "ui"
i18n = (ui / "src/lib/i18n.tsx").read_text(encoding="utf-8")
key_pattern = re.compile(r'^\s*"([^"]+)"\s*:', re.M)
keys = set(key_pattern.findall(i18n))
used = set()
for path in list((ui / "src").rglob("*.tsx")) + list((ui / "src").rglob("*.ts")):
    if path.name == "i18n.tsx":
        continue
    text = path.read_text(encoding="utf-8")
    for match in re.finditer(r'\bt\(\s*"([^"]+)"', text):
        used.add(match.group(1))
    for match in re.finditer(r't\(\s*challenge \? "([^"]+)" : "([^"]+)"', text):
        used.update(match.groups())
missing = sorted(item for item in used if item not in keys)
print(f"missing {len(missing)}")
for item in missing:
    print(item)
