# Makes the add-on's zip as .github/workflows/release.yml does, for trying it here: dist/wyspa-<version>-x64.zip and dist/addons.json.
import hashlib, json, os, re, zipfile
v = re.search(r'^version = "(.*)"', open('Cargo.toml', encoding='utf-8').read(), re.M)[1]
os.makedirs('dist', exist_ok=True)
z = f'dist/wyspa-{v}-x64.zip'
with zipfile.ZipFile(z, 'w', zipfile.ZIP_DEFLATED, compresslevel=9) as f:
    f.write('target/release/wyspa.exe', 'wyspa.exe')
    for n in ('LICENSE', 'README.md', 'UPSTREAM.md'): f.write(n)
    f.write('vendor/rf-glass/LICENSE', 'LICENSE-rf-glass')
b = open(z, 'rb').read()
e = json.load(open('addon.json', encoding='utf-8'))
e['version'] = v
e['files'] = {'x64': {'url': f'http://127.0.0.1:8765/wyspa-{v}-x64.zip', 'sha256': hashlib.sha256(b).hexdigest(), 'size': len(b)}}
json.dump({'addons': [e]}, open('dist/addons.json', 'w', encoding='utf-8'), indent=2, ensure_ascii=False)
print(z, len(b), e['files']['x64']['sha256'])
