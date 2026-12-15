"""Optional asset archaeology only. Never resolve a sibling checkout implicitly."""
import json
import os
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CONFIG = json.loads((ROOT / 'tools/product-source.json').read_text())
COMMIT = CONFIG['commit']


def product_root(override=None):
    checkout = override or os.environ.get('PUPPYONE_PRODUCT_ROOT')
    if not checkout:
        raise SystemExit(f'Set PUPPYONE_PRODUCT_ROOT to the archived asset source at {COMMIT}.')
    product = (ROOT / checkout).resolve()
    if not product.is_dir():
        raise SystemExit(f'Product checkout {product} is missing (product-source.json pins {COMMIT}).')
    head = subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=product, text=True).strip()
    if head != COMMIT:
        raise SystemExit(f'Product checkout {product} is at {head}; product-source.json pins {COMMIT}.')
    return product
