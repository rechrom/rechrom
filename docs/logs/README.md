# Engineering logs

Keep findings that change how we debug, design or verify Rechrom. A useful
entry answers a question another engineer would otherwise have to investigate
again. A result that rules out a plausible explanation can be worth an entry
even when the root cause is open.

## Index

| Area | Question | Finding |
| --- | --- | --- |
| iOS | [Why can a fast Metal frame appear a refresh late?](ios/metal-drawable-recycling.md) | In the recorded case, drawable acquisition and submission moved by a refresh while GPU execution barely moved. The exact queue branch remains open. |
| iOS | [Should CAMetalDisplayLink drive iOS BeginFrames?](ios/metal-display-link.md) | Keep the default. The single-source browser trial issued 113 present requests/s but displayed 58.3 frames/s during scrolling. |
| iOS | [Does returning from CATransaction.commit mean the frame was sent?](ios/iosurface-transaction-timing.md) | Nested commits can return before sending. Probe label refreshes coincide with a shorter handoff and more work in the following update. |
| iOS | [Why can smooth IOSurface scrolling follow a drag one update late?](ios/iosurface-scroll-latency.md) | All 597 comparable images missed the regular commit. In 534 associated pairs the system swaps were one apart. |
| iOS | [How do Flutter and WebKit get a drag into a CA update?](ios/flutter-webkit-drag-timing.md) | Flutter brings frame requests forward. WebKit can move existing pixels independently of web-process repaint. |
| iOS | [Why can a single Metal canvas look smooth while mixed motion stutters?](ios/metal-game-frame-pacing.md) | A server-driven animation reproduced 60 new images over 90 swaps with zero app transaction sends. The model and presentation intervals alternated in opposite phases. |
| iOS | [Can Metal join a swap after a UIKit commit?](ios/metal-image-queue-sampling.md) | A later Metal request joined a swap even after transaction receipt. All 540 matched opaque images still trailed their originating tick by one or two swaps. |

## Where to write

- Use `docs/logs/<area>/<topic>.md`. Use lowercase names with hyphens.
  Search this index and the relevant subsystem first.
- Keep one entry per question. Update it as evidence changes. Retain the
  version and conditions of an older result when they explain a difference.
  Add a row here when introducing a topic.
- Link to existing subsystem notes, code and fixtures. Keep setup instructions
  in the owning README and permanent engineering rules in their usual home.
- Keep raw traces, videos, system binaries, generated reports, personal paths,
  signing details and device identifiers out of Git. Include enough small,
  anonymized examples to make the reasoning checkable without local files.

## How to write

Write in English. Start with the finding and its scope. Prefer a short ASCII
diagram for ownership, timing or data flow. Use fenced `text` blocks, spaces
and labels that survive plain-text viewing. Aim for 80 columns in diagrams.
Define the direction of arrows, units and time origin. Label inferred edges
explicitly. Use a table when exact numbers matter.

Distinguish the strength of individual claims, especially in a mixed entry.

| Label | Meaning |
| --- | --- |
| Observed | A recording or measurement shows this under the stated conditions. |
| Verified | Source, disassembly or a controlled comparison establishes this specific claim. |
| Inferred | The evidence fits this explanation. Name the missing link or a competing explanation. |
| Open | State what observation would distinguish the remaining explanations. |

For measurements, identify the build, workload, comparison, sample selection
and clock. Report missing data and distinguish a representative example from
an aggregate. For binary analysis, include the image build, architecture,
UUID when available, symbol and address convention. A branch in an image
does not establish that a recorded frame executed it.

## Starting an entry

Use the headings that help answer the question. Keep the first paragraph
useful on its own.

```text
# <Question>

<Main finding, scope and remaining uncertainty.>

## Setup
<Build, inputs, what changed and what stayed fixed.>

## Evidence
<Small diagram or table, units, measurements and source locations.>

## Interpretation
<Which links are verified, inferred or ruled out? Under what conditions?>

## Implications for Rechrom
<What should a future reader check or decide differently?>

## Open questions
<What evidence could change the conclusion?>
```
