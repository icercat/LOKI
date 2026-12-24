# Loki interface: layers

Loki looks like well-made contemporary software whose parts are real sheets of material. Depth says what a thing is: what lies low is background, what is raised can be read or picked up, what floats is being used now. Fine edges and stacked shadows carry it; there is no ornament.

The tokens are in `apps/desktop/src/styles/tokens.css`.

## Surfaces

| Layer | Used for |
|---|---|
| Canvas | The window itself: the sidebar lies directly on it |
| Sheet | The conversation and the trace, set in 8px from the window's edge |
| Raised | Cards, buttons, your messages, the selected row |
| Float | The composer, dialogs, the quick window, the character's bubble |
| Tray | A shallow recess that holds raised cards |
| Well | Cut into a surface: inputs, tracks, the bed of a segmented control |

**Tray and card** is the one container. A tray carries the title, one or more raised cards carry the content, and actions sit on the tray below. Every part Loki writes, tool approval and the figures in the trace use it (`src/genui/Panel.tsx`, `src/styles/surfaces.css`).

## Edges and shadows

- `--hair` is one device pixel at any scale. It is drawn as a shadow, so it never takes up space.
- `--lit` is light from above: a bright top edge and a trace of shade at the bottom.
- `--e1` to `--e4` stack the edge, the light, a tight contact shadow and wider, softer ones with negative spread. 1 is a control, 2 a card, 3 the composer, 4 a dialog. `--e2-in` is 2 inside a tray, where the shade has to end within the rim.
- Shadows are tinted with the ink's own hue, never plain grey.
- In the dark a shadow says little: a higher surface is lighter, with a brighter edge.

The quick window and the character's window are transparent, so their shadows must end inside the clear margin: `QUICK_EDGE` in `Quick.tsx` (24px) equals `--clear` in `quick.css`; the bubble has 10px at each side.

## Shape and space

Nested corners share a centre: inner radius = outer radius − padding (card 12, padding 4, tray 16). 4px grid. Reading measure 712px.

## Type

Geist with Noto Sans TC. Geist Mono only for addresses, commands and identifiers. Hierarchy comes from weight (500 and 600), size and colour. Figures are tabular. Fonts are bundled, so Windows and macOS draw the same letters.

## Colour

A theme supplies `--accent`, `--ground` and `--ink`; `--on-accent` is whichever of ink or white reads on the accent. Everything else is mixed from these.

The accent is for send, what is switched on, the highlighted value of a chart and the small mark on the open conversation. It is never a text colour. Status colours are only for status.

Two more places carry colour because it is the content: photos, and temperature, where the same degrees have the same colour in every reply.

## Conversation

- Your message is a raised bubble on the right. Loki's reply is plain text on the sheet; only its parts are cards.
- When a message was tried more than once, its attempts stand on a hairline above the reply. Each opens its trace.
- The character stands by the newest answer and says what it is doing.
- A command is shown in full, with its reason first and the folder it runs in. What the app finds risky is red; what the reviewer doubts is a line of its own.
- Photos are the only things that lie askew. A pile is a stack of prints: a white margin, an uneven fan, a shadow on whatever lies below. Dragging the top one aside slips it under the others. Spread out, all outer edges meet the tray and each photo keeps its proportions; only a very long or tall one is cropped until it is opened.
- Of things compared side by side, the one Loki would take lies one layer higher and has the solid button.
- Of steps to follow, only the one at hand is a raised card; the others lie on the tray.
- What the reader turned to in a part (the photo on top, the step, the answers) stays when they come back to the conversation.
- What a dream changed lies in the memory page. Two memories that disagree share one well: delete one, or keep both.

## Motion

120 to 240ms, only `transform`, `opacity` and colour. Raised things sink slightly when pressed; the key of a segmented control slides. Nothing loops except the character. A photo that goes to the back of a pile takes 360ms, because it travels out and in again. Reduced motion removes all of it.

## Rules

- Depth must mean something. If two things do the same job, they lie at the same height.
- No pulsing, glows, atmospheric gradients, textures, emoji icons or all-caps labels.
- Text contrast is 4.5:1 or better in both themes. Keyboard focus is always visible.
- Icons are drawn with a 1.5px stroke.
- Parts Loki writes are data. They are validated, never markup, and only the newest finished reply accepts input.
