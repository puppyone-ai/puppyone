#!/usr/bin/env python3
"""Check reviewed live-file protocol inputs, without editing either reference."""
import hashlib
import json
import os
from pathlib import Path

from product_source import product_root

root = Path(__file__).resolve().parents[1]
receipt = json.loads((root / 'fixtures/cloud/provider-reference.json').read_text())
changed = []
count = 0
if not os.environ.get('PUPPYONE_CLOUD_ROOT'):
    raise SystemExit('Set PUPPYONE_CLOUD_ROOT to the reviewed Cloud checkout and PUPPYONE_PRODUCT_ROOT to v0.4.4.')
roots = {'desktop': product_root(), 'cloud': Path(os.environ['PUPPYONE_CLOUD_ROOT'])}
for name, source in receipt['sources'].items():
    reference = roots[name]
    for relative, expected in source['inputs'].items():
        path = reference / relative
        count += 1
        if not path.is_file() or hashlib.sha256(path.read_bytes()).hexdigest() != expected:
            changed.append(f'{name}:{relative}')
if changed:
    raise SystemExit('Live Cloud protocol reference drift; review before repinning:\n' + '\n'.join(changed))
print(f'Live Cloud protocol reference verified: {count} working-tree inputs across {len(receipt["sources"])} recorded repository revisions')
