# Mobile layout guide

The phone shell for apps on the egui_bench look. The code is `crates/app/src/nav.rs`, with no vehicle code in it, so it can move to egui_bench unchanged.

## The pick

Three shells were mocked at 390x844 in `docs/mockups/mobile/`:

- a: a bottom bar of four destinations plus a more key that opens a grouped sheet.
- b: a drawer from a header menu key.
- c: a home screen of large destination cards, one task at a time with a back key.

a is built. The main tasks are reached with one thumb tap and no gesture. The drawer hides every destination behind a tap at the top of a tall phone, and the cards cost two taps for each switch between codes and live data, which is the common move in a workshop. The more sheet keeps the rare destinations to two taps and groups them by task. The built screens are `built-shell-phone.png`, `built-sheet-phone.png` and `built-shell-tablet.png`.

## Breakpoint

`WIDE_MIN` is 700 points. The header strip wraps to at most 3 rows at 700 points with the 14 labels (the existing strip test allows 3 rows below 1000), and every phone, even the widest in landscape-free portrait at 412, is far below it. The widest phone in portrait is 412, a tablet in portrait is 800, so 700 puts every phone in the shell and every tablet and laptop in the strip. The check runs every frame on the live window width, so a rotating tablet changes at once. The state, the views and the one `Tab` model are the same in both.

## What to reach for

- Bottom bar: at most 5 slots, `BAR_MAX`. Four destinations and the more key. The bar height is `BAR_H`, 56 points, and the whole slot is the tap target. The active slot has the READOUT mark on top and VALUE text, the others LEGEND.
- More sheet: a bottom sheet over a 150 alpha backdrop, the destinations not on the bar, in one level of groups headed by a legend. Each row is `TAP_H`, 44 points. A group that needs a warning gets a hint under its heading (service says that writes are off until allowed in settings). It closes on a row, the close row, the backdrop, or back.
- Header: the title of the current destination in the legend font, the status lamps at the right, and a back key left of the title when the destination is not on the bar and there is somewhere to go back to. Escape does the same.
- Back: closes the sheet first, then walks the trail of previous destinations (8 deep).
- A destination as a card is for a home screen. Do not add one beside the bar.

## Spacing and colour

Sheet padding is 12, row gap 6, content margin 10, the same as the desktop panels. Keys keep `KEY_H` or more, and the nav rows are taller still. Colours are unchanged: PANEL for the bar and sheet, WELL for rows, ETCH for rules, READOUT for the active mark, FAULT and WARN only for state. On Android the bar keeps a 24 point bottom inset.

## Modals on a phone

A modal is as wide as the screen minus 32, never wider than its desktop width. The body scrolls, the footer keys stack one per line at full width, and the destructive key is last and outlined in FAULT. Typed confirmations stay.

## Review checklist

- At 390x844, 412x900 and 1280x800 no text runs past the right edge and nothing scrolls sideways.
- The bar shows at most 5 items and every other destination is in the sheet.
- Every destination is reachable in at most two taps.
- Back closes the sheet, then returns to the previous destination.
- Rotating from landscape to portrait keeps the destination and its state.
- Tap targets are at least 44 points high in the shell.
- A group with writes says so in the sheet.
- No new colour, no dash in any label.
