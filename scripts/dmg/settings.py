# dmgbuild's settings (scripts/dmg/build). `defines` gives `app` (the .app's path) and `dir` (this folder).
import os

app = defines["app"]  # noqa: F821 (dmgbuild's global)
here = defines["dir"]  # noqa: F821

files = [app]
symlinks = {"Applications": "/Applications"}
# background.svg draws the arrow and the note around these two points.
# Hidden files sit out of view, for a Finder that shows them.
icon_locations = {
    os.path.basename(app): (170, 170),
    "Applications": (470, 170),
    ".background.tiff": (170, 900),
    ".DS_Store": (470, 900),
}
icon_size = 96
text_size = 13
background = os.path.join(here, "background.png")
# 480 points of background under a 32-point title bar.
window_rect = ((200, 200), (640, 512))
show_status_bar = False
show_tab_view = False
show_toolbar = False
show_pathbar = False
show_sidebar = False
default_view = "icon-view"
