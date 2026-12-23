# Loki interface: the line and the tickets

## Three directions considered

1. **The line and the tickets.** A conversation is a transit line in the theme colour, and everything Loki hands you is die-cut card stock you can punch or tear. A screenshot shows one thick yellow line with stations down the page, a side track ending in a buffer where a reply failed, and a perforated ticket with a chart on it.
2. **Inside the creature.** Panels are big ink blobs with horn-shaped corners. A screenshot shows black rounded masses and yellow points. Rejected: the shape is the only idea, and it tires within a day.
3. **Field notebook.** Ruled pages, margin notes, taped-in cards. Rejected: any journaling or AI notes app could ship it.

Direction 1 is the one built. It grows out of what the product already is (a timeline with branches and an inspectable record), so none of it is added for looks.

## The idea

- **Line.** 10px in the theme accent with an ink edge. It is painted from the first message to the newest answer, where the character stands; from there to the input it is an empty track, not yet travelled.
- **Station.** Each message you send is a stop: a ring on the line and your words set large, with the time. The reply follows underneath. No chat bubbles.
- **Side track.** A failed or stopped attempt leaves the line and ends in a buffer stop. It opens the record of that attempt.
- **Ticket.** Components in a reply, tool approval and the quick window are card stock: notched edges, a perforation where a part comes away, a stub for the label.
- **Timetable.** The trace is read as a timetable: stops down a line, each with its duration.
- **The character** stands at the head of the line, next to the newest answer. It is the only illustration.

## Type

| Role | Face |
|---|---|
| Stations and headings | Chiron GoRound TC 700, rounded like the character |
| Big figures | Bricolage Grotesque 700, tabular |
| Body | Geist, Noto Sans TC for Chinese |
| Records, addresses, tokens | Geist Mono |

All OFL, bundled from Fontsource, so Windows and macOS draw the same letters.

## Colour

A theme supplies `--accent`, `--ground`, `--ink`; `--on-accent` is whichever of ink or white reads on the accent. Everything else is mixed from these.

The accent marks *where you are and what you can take*: the line, the open conversation, send, a switch that is on, the newest bar of a chart. It is never used as text colour. Status colours are only for status. Ground is white; dark mode is near-black with the card stock raised one step, and the line keeps full strength.

## Material

- Card stock has a faint paper grain, a die-cut outline made with `drop-shadow` (so notches keep their edge), and no border-radius larger than 14px.
- Perforation means "this part comes off or belongs apart". It is not a divider.
- A punched hole means done. Choosing a tear-off stub sends it.
- Depth has three levels: the page, a ticket lying on it, something floating (composer, dialog, quick window).

## Spacing and shape

4px grid. Line column 64px wide (52px in narrow windows), reading measure 680px. Controls 36 or 44 high. Radius 8 (controls inside tickets), 14 (tickets, panels), pill (buttons, composer keys).

## Motion

Only `transform`, `opacity`, `clip-path`, `filter`.

- A ticket feeds out from its top edge as its line arrives (clip-path, 320ms).
- A station drops onto the line when you send.
- A punch scales into its hole; a stamp settles onto a sent form.
- Panels slide in 280ms. Press is `scale(0.97)`.
- Nothing loops except the character. Reduced motion removes all of it.

## Rules

- The line is the only continuous coloured shape on screen.
- One ticket style; components differ by layout, not by decoration.
- No pulsing, glows, gradients for atmosphere, emoji icons or all-caps labels.
- Text contrast 4.5:1 or better in both themes; focus is a 2px blue ring everywhere.
- Parts Loki writes are data. They are validated, never markup, and only the newest finished reply accepts input.
