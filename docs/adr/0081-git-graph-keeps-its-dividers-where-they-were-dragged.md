# Git Graph Keeps Its Dividers Where They Were Dragged

Status: accepted 2026-11-30. Amends ADR 0079, whose column widths and split positions were not remembered.

ADR 0079 opens Git Graph with the branches 180 px wide, the right column 300 px and the details 240 px high, the commits taking the rest. Kit's resizable panels grow with their container by default, and once drawn they rescale in proportion whenever it changes, so a Git Graph that first drew in a narrow Pane, or whose window then grew, gave the side columns most of the room and left the commits the narrowest. A drag also lasted only while the Pane stayed on screen: switching Tabs and back put the defaults back.

**The side columns keep their size.** The branches, the right column and the details under the files are Kit's fixed panels: they keep their size as the Pane resizes, and the commits, or the files, take the difference, as in IDEA. A Pane narrower than both side columns and the commits' 100 px clips the right column rather than shrinking the sides.

**A drag is remembered.** When a drag ends, the three sizes go into the GUI state file (ADR 0023) as one Git Graph layout, `None` for any never dragged, which every Git Graph on every Device opens with afterwards: they are this Client's presentation, like the sidebars' widths. A Git Graph already open keeps its own until it is drawn afresh. The filters and the selection stay unremembered, as do the commit table's column widths, which ADR 0079 resets whenever the table's width changes.

Tests: a Git Graph opens with the widths and the details' height the state file holds; the side columns keep them as the window grows while the commits take the difference; dragging the right column's edge is what the state file would write. Without the fixed panels the first of these fails.
