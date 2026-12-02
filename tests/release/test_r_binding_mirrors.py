"""Check the shared surface of the independently distributable R bindings."""

from pathlib import Path

import pytest

BINDINGS = Path(__file__).resolve().parents[2] / "bindings" / "r"
FULL = BINDINGS / "nirs4allformats"
LITE = BINDINGS / "nirs4allformatslite"

# Package-level help, package identity and feature tests are profile-specific.
PROFILE_FILES = {
    "R/nirs4allformats-package.R",
    "R/nirs4allformats.lite-package.R",
    "man/nirs4allformats-package.Rd",
    "man/nirs4allformats.lite-package.Rd",
    "tests/testthat/test-feature-profile.R",
}
PACKAGE_NAME_FILES = {
    "NAMESPACE",
    "R/native.R",
    "tests/testthat.R",
    "tests/testthat/test-version.R",
}


def mirrored_paths(package: Path) -> set[str]:
    shared = {
        path.relative_to(package).as_posix()
        for directory in ("R", "man", "tests")
        for path in (package / directory).rglob("*")
        if path.is_file() and path.suffix in {".R", ".Rd"}
    } - PROFILE_FILES
    return shared | {"NAMESPACE", "src/rust/src/lib.rs"}


@pytest.mark.parametrize("relative", sorted(mirrored_paths(FULL) | mirrored_paths(LITE)))
def test_r_binding_mirror(relative):
    full = (FULL / relative).read_bytes()
    lite = (LITE / relative).read_bytes()
    if relative in PACKAGE_NAME_FILES:
        lite = lite.replace(b"nirs4allformats.lite", b"nirs4allformats")
    assert full == lite, f"Update both R packages for changes to {relative}"
