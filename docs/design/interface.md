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
| Tray | A shallow recess for groups of settings |
| Well | Cut into a surface: inputs, tracks, the bed of a segmented control |

**A reply has no containers.** What Loki lays out lies on the page like the words around it, on the same left edge, with nothing drawn around it (`src/genui/Part.tsx`). A box would make it a small program inside the answer; without one it is the answer. Size, weight, space and alignment hold a part together. Lines are for tables and for things that lead on to each other. Only what can be pressed or picked up is raised: buttons, answers, photos, colours. A tool that asks for permission is one raised card, because it interrupts.

## Edges and shadows

- `--hair` is one device pixel at any scale. It is drawn as a shadow, so it never takes up space.
- `--lit` is light from above: a bright top edge and a trace of shade at the bottom.
- `--e1` to `--e4` stack the edge, the light, a tight contact shadow and wider, softer ones with negative spread. 1 is a control, 2 a card, 3 the composer, 4 a dialog.
- Shadows are tinted with the ink's own hue, never plain grey.
- In the dark a shadow says little: a higher surface is lighter, with a brighter edge.

The quick window and the character's window are transparent, so their shadows must end inside the clear margin: `QUICK_EDGE` in `Quick.tsx` (24px) equals `--clear` in `quick.css`; the bubble has 10px at each side.

## Shape and space

Nested corners share a centre: inner radius = outer radius − padding (card 12, padding 4, tray 16). 4px grid. Reading measure 712px.

## Type

Geist with Noto Sans TC. Geist Mono only for addresses, commands, lines of a file and identifiers. Hierarchy comes from weight (500 and 600), size and colour. Figures are tabular. Fonts are bundled, so Windows and macOS draw the same letters.

## Colour

A theme supplies `--accent`, `--ground` and `--ink`; `--on-accent` is whichever of ink or white reads on the accent. Everything else is mixed from these.

The accent is for send, what is switched on, the highlighted value of a chart and the small mark on the open conversation. It is never a text colour. Status colours are only for status, and for lines of a file that come (`--added-bg`) or go (`--removed-bg`).

Two more places carry colour because it is the content: photos, and temperature, where the same degrees have the same colour in every reply.

## Conversation

- Your message is a raised bubble on the right. Loki's reply is plain text on the sheet, and its parts lie on the sheet too.
- When a message was tried more than once, its attempts stand on a hairline above the reply. Each opens its trace.
- The character stands by the newest answer and says what it is doing.
- A command is shown in full, with its reason first and the folder it runs in. What the app finds risky is red; what the reviewer doubts is a line of its own.
- What Loki does on the way is an open list above the reply, a line for each step: a small icon, what it does, and to what. Light passes over the one that is going on. When the reply is there the list folds to 「做了 6 步」 and opens again in the same place; what lies below glides. One step alone stays as it is. Things nobody would look for, such as the clock, are left out.
- A change to a file is shown before it happens: the name of the file, then every line that comes or goes with its sign and a soft green or red behind it. The sign carries the meaning; the colour helps to find it. The trace keeps the same lines.
- What may go on without asking is one quiet pill in the header that says what and for how long. Taking it back ends all of it.
- While Loki works, a new message joins in. The stop key stands beside the send key, never in its place.
- Files wait above the words in the composer, each as a chip with its name, its size and a thin line for how far it has come. In a message they lie in the bubble. While files are held over the conversation, the page steps back and the composer says that they can be let go.
- Photos are the only things that lie askew. A pile is a small deck of prints at the left edge, never as wide as the page: a white margin, a shadow on whatever lies below, and the next ones looking out at the right, each a little smaller and more askew. In a pile, and wherever a picture is only a preview, it is a square with wide round corners. It is read from right to left: the top one goes off to the left and slips under the others. Spread out, all outer edges meet the edges of the text and each photo keeps its proportions; only a very long or tall one is cropped until it is opened.
- Of things compared side by side, the one Loki would take has the mark and the solid button.
- Of steps to follow, the one at hand is told in full beside a large number; the others are one line each.
- Search results are a list to read: where it is from, the title, two lines, a picture if there is one. The site is taken from the address, never from what the model says. Its icon stands before it if Loki has read a page there; a globe or a file otherwise.
- A draft is quoted beside a rule, which takes the colour of the focus while it is edited.
- What the reader turned to in a part (the photo on top, the step, the answers) stays when they come back to the conversation.
- What a dream changed lies in the memory page. Two memories that disagree share one well: delete one, or keep both.

## Welcome

- Loki stands large at the left and does the talking; the sheet at the right holds one question at a time. The first screen has nothing but a greeting and one button.
- Each step says what the user gets, not how it works, and each can be skipped. A long download goes on while the user does.
- Loki says that something works only once it does.

## Motion

120 to 240ms, only `transform`, `opacity` and colour. Raised things sink slightly when pressed; the key of a segmented control slides. Nothing loops except the character. One other thing does: light passes over words and places that are waiting for something, sideways and never in and out. A photo that goes to the back of a pile takes 360ms, because it travels out and in again. Reduced motion removes all of it.

A reply appears at an even pace, whatever the rhythm of the model: words come in softly, and the page glides along instead of jumping by lines. Scrolling up lets go of it (`src/ui/flow.ts`, `useFollow.ts`).

The character walks on the lower edge of the screen or on the taskbar, now and then and never while it speaks or is held. Dropped in mid-air it falls and lands. It stands still when 四處走動 is off or motion is reduced.

## Rules

- Depth must mean something. If two things do the same job, they lie at the same height.
- No pulsing, glows, atmospheric gradients, textures, emoji icons or all-caps labels.
- An amount of something is a 4px line with its figures beside it, such as the memory of the graphics card in the sidebar. It takes the colour for trouble only when it is nearly full, and then it says so in words.
- Text contrast is 4.5:1 or better in both themes. Keyboard focus is always visible.
- Icons are drawn with a 1.5px stroke.
- Parts Loki writes are data. They are validated, never markup, and only the newest finished reply accepts input.
