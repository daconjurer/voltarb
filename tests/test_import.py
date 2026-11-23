import tomllib
from pathlib import Path

import voltarb


def test_version_matches_the_workspace() -> None:
    cargo = tomllib.loads((Path(__file__).parents[1] / "Cargo.toml").read_text())
    assert voltarb.__version__ == cargo["workspace"]["package"]["version"]
