project = "nirs4all-formats"
author = "G. Beurier"
copyright = "2026, G. Beurier"

extensions = [
    "myst_parser",
    "sphinx_design",
    "sphinx_copybutton",
    "sphinx.ext.autosectionlabel",
    "sphinx.ext.mathjax",
    "sphinxext.opengraph",
]

myst_enable_extensions = [
    "colon_fence",
    "deflist",
    "fieldlist",
    "substitution",
    "tasklist",
    "attrs_inline",
    "dollarmath",
]
myst_heading_anchors = 3

autosectionlabel_prefix_document = True

source_suffix = {
    ".rst": "restructuredtext",
    ".md": "markdown",
}
root_doc = "index"
html_theme = "furo"

# Internal maintainer implementation and release operating notes.
exclude_patterns = ["_build", "Thumbs.db", ".DS_Store", "DIRECTIONS.md", "dev"]

html_static_path = ["_static"]
html_favicon = "_static/brand/favicon.ico"

html_theme_options = {
    "light_logo": "brand/horizontal.svg",
    "dark_logo": "brand/horizontal-dark.svg",
}

# Open Graph / social cards
ogp_site_url = "https://nirs4all-formats.readthedocs.io/en/latest/"
ogp_image = "https://nirs4all-formats.readthedocs.io/en/latest/_static/brand/og.png"
