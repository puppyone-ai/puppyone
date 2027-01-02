"""Cross-client contract fixtures live at the root, outside the Cloud image."""

from pathlib import Path

SHARED_CONTRACTS = Path(__file__).resolve().parents[4] / "contracts"
