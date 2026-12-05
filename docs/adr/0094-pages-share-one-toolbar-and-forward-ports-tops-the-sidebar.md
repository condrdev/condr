# Pages Share One Toolbar and Forward Ports Tops the Sidebar

Status: accepted 2026-12-05. Amends ADR 0061, whose Ports page had a column of Devices, a form at its top and an entry at the bottom of the sidebar; ADR 0082, whose Experts page had a header of its own with a title and ✕; ADR 0091, whose rows at the top of the sidebar were Search, Tasks and Experts; and ADR 0092, whose Tasks toolbar took small buttons.

Tasks, Experts and Ports cover the content area alike, and each topped itself differently. Tasks had a slim toolbar of small buttons, the scope on the left and Layout on the right, no title and no ✕. Experts had a tall header, its title large and centred over the cards with a ✕ at the window's edge. Ports had a third header, its title and scope in two sizes and a small ✕. Each repeated the name the title bar already shows. Ports itself spent a column on Devices, which with the usual one remote Device chose nothing; its form named its local port "Same"; its cards, wide and sparse, showed the address twice and "0 connections"; and without a remote Device it said so in a line of grey. Its way in, ⇄ at the bottom of the sidebar, was the one page not at the top.

## Decision

**One toolbar tops each page.** `pages::page_toolbar` is a bar the window's width with a rule under it: on the left what the page shows or the way back, on the right its actions, in buttons of Kit's default size. The page's name is the title bar's, so the bar has no title, and no page has a ✕: its row in the sidebar opens and closes it, as Tasks' does (ADR 0092).

| Page | Left | Right |
|---|---|---|
| Tasks | the scope, as a breadcrumb menu | Layout |
| Experts, its cards | the Device | New Team |
| Experts, a Team | ←, its avatar and name | Start, Edit, ⋯ |
| Forward Ports | the Device, with any remote Device | Forward a Port |

The cards of Experts and Forward Ports stay centred under it, three to a row.

**One Device menu.** The three pages' Device menus look alike: a ghost button with the filter icon and what is chosen, its rows drawn as Tasks' scope rows, a Device not connected marked, and the menu shown with a single Device too; only a page without any Device leaves it out. Tasks and Forward Ports start it with All Devices, which Tasks called All; Experts has none, since a Team is kept on one Device, and shows no counts, since it lists only the chosen Device's Teams.

**Ports is Forward Ports.** The interface calls the page, its row, its Settings switch and its action Forward Ports, in Chinese too, as Tasks and Experts are; the code keeps `ports`, `[client.sidebar] ports` and `toggle-ports`.

**Its row tops the sidebar.** Under Experts, in the main window and in a remote Device's window or its Workspace's; a local Device's has nothing to forward, so its windows have no row. It shows the window's count of forwards on its right; collapsed, its icon, the count in the tooltip. Settings > Sidebar has a switch for it, on by default. `toggle-ports`, without a default key, opens and closes it, and Search lists it. ⇄ N at the bottom of the sidebar is gone.

**The page.** The toolbar's menu narrows it to one Device, shown with a single remote Device too, so the page reads the same with one or several; only without any is it left out, each Device with its count and one not connected marked, as Tasks' scope menu draws them. Each forward is a card: the Device's port, its Device when the page shows several, `→ localhost:<port>` as a link, a line only when something is worth saying (the local port differs, the last connection was refused, the Device or its Stream connection is reconnecting), its connections when there are any, and Open in Browser; Copy Address and Stop are under ⋯. The card itself does nothing on a click, so a stray one opens no browser. A reconnecting card is dimmed, as before.

**Forward a Port is a dialog.** The toolbar's button opens it: the Device, always offered, the page's when it shows one, a Device not connected shown but not chosen; the Device's port; and the local port, optional, with what leaving it empty does said under it. A port that is not one, or one already forwarded, is refused under its field, and what fails beyond them, the Device or its Stream connection, under the form (ADR 0020). The dialog stays until the forward is bound, then closes on its card; a forward that fails after it was closed raises a toast.

**What the page says without a card.** Without a remote Device: that none is connected, and Connect Remote Device, its menu as in the sidebar. With one but nothing forwarded: that nothing is, and Forward a Port. Neither explains forwarding under it.

## Considered

- **Tasks' slim toolbar of small buttons for all three.** Declined: Experts had just moved to Kit's default size, and two sizes of button on the same kind of bar read as unfinished.
- **The toolbar following the cards' centred column.** Declined: Tasks' cards fill the window, and a bar that moved with the page would put the same controls in different places.
- **Forwards as rows of a table, as VS Code's Ports panel lists them.** Declined: cards match Experts, and a forward has more to say than a row holds when it waits or was refused.
- **Keeping the form on the page.** Declined: it took the top of the page for something done now and then, and Experts' New Team opens its own form too.

## Tests

The Forward Ports row opens the page and closes it; with one remote Device the toolbar has its Device menu and the page says nothing is forwarded; Forward a Port opens its dialog, its Device offered, refuses a port that is not one under its field and closes on the bound forward, whose card shows its ⋯ and whose count shows on the row; Stop ends it. Without a remote Device the page offers Connect Remote Device and no Forward a Port, and a local Device's window has no row; a Device removed while the page shows it reads as All Devices. Experts' row closes Experts, which has no ✕, and its Device menu shows with a single Device. Each of Settings > Sidebar's four switches hides its row and its collapsed icon, and `ports` reads back from the config.
