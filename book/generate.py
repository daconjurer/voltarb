"""Generates the book's chapters that come from code: the Python API reference and the quickstart.

Run it before `mdbook build`, from the repository root: `uv run python book/generate.py`.
The output is ignored by git, so the pages always match the current docstrings and notebook.
"""

from __future__ import annotations

from pathlib import Path

import griffe
from nbconvert import MarkdownExporter
from traitlets.config import Config

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "book" / "src"
API = SRC / "python"
NOTEBOOK = ROOT / "notebooks" / "01-quickstart.ipynb"

# One page per public module; the type aliases in `_api` are documented with the package.
PAGES = {
    "index.md": "voltarb",
    "terminal.md": "voltarb.terminal",
    "plot.md": "voltarb.plot",
}
TYPE_ALIASES = ["Currency", "Prices", "Terminal"]


def main() -> None:
    package = griffe.load(
        "voltarb",
        search_paths=[ROOT / "python"],
        resolve_aliases=True,
    )
    assert isinstance(package, griffe.Module)
    API.mkdir(parents=True, exist_ok=True)
    for page, path in PAGES.items():
        (API / page).write_text(module_page(package, path), encoding="utf-8")
    quickstart()


def module_page(package: griffe.Module, path: str) -> str:
    """A module's page: its docstring, then each public object."""
    module = package if path == "voltarb" else package[path.removeprefix("voltarb.")]
    assert isinstance(module, griffe.Module)
    lines = [f"# `{path}`", "", docstring(module), ""]
    for name in public_names(module):
        lines += object_section(name, target(module[name]))
    if path == "voltarb":
        lines += ["## Types", "", "Aliases used in the signatures above.", ""]
        api = package["_api"]
        for name in TYPE_ALIASES:
            alias = api[name]
            lines += [
                f"### `{name}`",
                "",
                "```python",
                f"type {name} = {alias.value}",
                "```",
                "",
            ]
    return "\n".join(lines).rstrip() + "\n"


def public_names(module: griffe.Module) -> list[str]:
    """`__all__` when the module has one, else the names it defines itself, in source order."""
    if module.exports is not None:
        names = [str(n) for n in module.exports]
        # Modules get their own page; the version is shown nowhere else worth linking.
        return [
            n
            for n in names
            if not isinstance(target(module[n]), griffe.Module) and n != "__version__"
        ]
    return [
        n for n, m in module.members.items() if not n.startswith("_") and not m.is_alias
    ]


def target(obj: griffe.Object | griffe.Alias) -> griffe.Object:
    return obj.final_target if isinstance(obj, griffe.Alias) else obj


def object_section(name: str, obj: griffe.Object) -> list[str]:
    if isinstance(obj, griffe.Function):
        return [
            f"## `{name}`",
            "",
            "```python",
            f"def {name}{signature(obj)}",
            "```",
            "",
            docstring(obj),
            "",
        ]
    assert isinstance(obj, griffe.Class), obj
    bases = f"({', '.join(str(b) for b in obj.bases)})" if obj.bases else ""
    lines = [
        f"## `{name}`",
        "",
        "```python",
        f"class {name}{bases}",
        "```",
        "",
        docstring(obj),
        "",
    ]
    fields = [
        a
        for n, a in obj.members.items()
        if isinstance(a, griffe.Attribute) and not n.startswith("_")
    ]
    if fields:
        lines += ["| Field | Type | Default | Description |", "| -- | -- | -- | -- |"]
        for a in fields:
            default = f"`{a.value}`" if a.value is not None else ""
            doc = a.docstring.value.replace("\n", " ") if a.docstring else ""
            # A `|` in a type would end the cell, even inside backticks.
            kind = str(a.annotation).replace("|", "\\|")
            lines.append(f"| `{a.name}` | `{kind}` | {default} | {doc} |")
        lines.append("")
    return lines


def signature(func: griffe.Function) -> str:
    """The signature as written in the source, `*` included."""
    parts: list[str] = []
    star = False
    for p in func.parameters:
        if p.kind is griffe.ParameterKind.keyword_only and not star:
            parts.append("*")
            star = True
        text = p.name if p.annotation is None else f"{p.name}: {p.annotation}"
        if p.default is not None:
            text += f" = {p.default}"
        parts.append(text)
    returns = f" -> {func.returns}" if func.returns else ""
    if len(", ".join(parts)) <= 60:
        return f"({', '.join(parts)}){returns}"
    return "(\n" + "".join(f"    {part},\n" for part in parts) + f"){returns}"


def docstring(obj: griffe.Object) -> str:
    return obj.docstring.value if obj.docstring else ""


def quickstart() -> None:
    """The quickstart notebook, executed, as a chapter with its plots alongside."""
    # nbconvert's built-in execute step, run in the notebook's own folder as Jupyter would.
    config = Config(
        {"ExecutePreprocessor": {"enabled": True, "kernel_name": "python3"}},
    )
    exporter = MarkdownExporter(config=config)
    body, resources = exporter.from_filename(
        str(NOTEBOOK),
        resources={"output_files_dir": "quickstart_files"},
    )
    (SRC / "quickstart-python.md").write_text(body, encoding="utf-8")
    for name, data in resources["outputs"].items():
        out = SRC / name
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_bytes(data)


if __name__ == "__main__":
    main()
