# Engineering logs

Keep findings that change how we debug, design or verify Rechrom. A useful
entry answers a question another engineer would otherwise have to investigate
again. A result that rules out a plausible explanation can be worth an entry
even when the root cause is open.

## Index

| Area | Question | Finding |
| --- | --- | --- |
| Architecture | [How do we refactor an engine into replaceable subsystems?](architecture/engine-refactoring.md) | Each base coordinates injected children. A nested compositor example, traffic-light table and Wasm comparison show how to verify replacement and measure size separately. |
| Architecture | [How can we shrink the full StyleEngine while preserving behavior?](architecture/style-wasm-size.md) | The smallest raw standalone module grew after Brotli relative to the other modes. The plan separates toolchain effects from source changes and checks CSS equivalence. |
| iOS | [How can Rechrom keep scrolling smooth and responsive at 120 Hz?](ios/scrolling.md) | Delayed drawable reuse disrupted cadence. A bounded wait brought 342 matched drag images into the current UIKit update. Visible latency remains open. |

## Where to write

- Use `docs/logs/<area>/<topic>.md`. Use lowercase names with hyphens.
  Search this index and the relevant subsystem first.
- Keep one entry per investigation. Fold related experiments, alternative
  designs and follow-up measurements into that entry. Retain the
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
