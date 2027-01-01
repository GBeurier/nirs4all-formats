#!/usr/bin/env python3
"""Generate the browser catalogue from the public support table."""

import argparse
import json
from itertools import takewhile
from pathlib import Path

HERE = Path(__file__).resolve().parent
CATALOGUE = HERE.parent / "docs" / "SUPPORTED_FORMATS.md"
OUTPUT = HERE / "formats.json"
STATUSES = {
    "Supported": "supported",
    "Scoped": "targeted",
    "Partial": "partial",
    "Adjacent": "adjacent",
    "Sourcing": "sourcing",
    "Out of scope": "outscope",
}


def catalogue_json() -> str:
    lines = CATALOGUE.read_text(encoding="utf-8").splitlines()
    start = lines.index("## Catalogue") + 2
    table = list(takewhile(lambda line: line.startswith("|"), lines[start:]))
    headers = [field.strip() for field in table[0].strip("|").split("|")]

    formats = []
    for line in table[2:]:
        cells = [field.strip() for field in line.strip("|").split("|")]
        row = dict(zip(headers, cells, strict=True))
        entry = {
            "name": row["Name"],
            "vendor": row["Vendor"],
            "ext": row["Extensions"].replace("`", ""),
            "variants": int(row["Variants"]),
            "ok": int(row["Validated"]),
            "partial": int(row["Partial"]),
            "planned": int(row["Planned"]),
            "blocked": int(row["Blocked"]),
            "status": STATUSES[row["NIRS coverage"]],
        }
        if row["Profile and evidence"].startswith("Rust only."):
            entry["access"] = "rust"
        total = sum(entry[field] for field in ("ok", "partial", "planned", "blocked"))
        if entry["variants"] != total:
            raise ValueError(f"Inconsistent variant counts for {entry['name']}")
        formats.append(entry)
    if not formats:
        raise ValueError(f"No format entries in {CATALOGUE}")

    order = {status: position for position, status in enumerate(STATUSES.values())}
    formats.sort(key=lambda row: (order[row["status"]], -row["ok"], row["name"].lower()))
    summary = {"families": len(formats)}
    for row in formats:
        status = row["status"]
        summary[status] = summary.get(status, 0) + 1
    summary["validated_variants"] = sum(row["ok"] for row in formats)
    summary["partial_variants"] = sum(row["partial"] for row in formats)
    return json.dumps({"summary": summary, "formats": formats}, ensure_ascii=False, indent=1) + "\n"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="check the tracked catalogue for drift")
    args = parser.parse_args()
    rendered = catalogue_json()
    if args.check:
        if not OUTPUT.exists() or OUTPUT.read_text(encoding="utf-8") != rendered:
            parser.exit(1, "demo/formats.json is stale: run python demo/gen_formats.py\n")
        return
    OUTPUT.write_text(rendered, encoding="utf-8")


if __name__ == "__main__":
    main()
