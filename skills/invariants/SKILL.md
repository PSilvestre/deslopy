---
name: invariants
description: Use deslopy and invariants.toml to simplify Python code, restrict field access, protect factories, and review changes against declared guarantees. Use when adding or reviewing an invariant, removing repeated validation, or investigating a permission violation.
---

# Simplify code with invariants

Start with a decision a caller can stop making. Identify the exact check, sort, merge, branch, or copy that can disappear.
Prefer a type or an existing operation if it can express the guarantee on its own.
Keep a record only when it protects a useful boundary.

## Check the tool

Use the project's normal deslopy binary. Older releases silently ignore the file.
Check that the `--sarif` rule list includes `invariant-write`. A clean result alone proves nothing.
For property suggestions, also check for `redundant-sort`.
If the project binary lacks a required rule, check for a preview at `~/.local/share/deslopy/bin/deslopy`.
Otherwise use a local deslopy checkout.
Run `cargo build --profile quick` there. Invoke its absolute `target/quick/deslopy` path from the Python project.
Use the project's interpreter with `--python` when necessary.

## Find a useful boundary

Look for several consumers repeating the same operation on the same field.
In a temporary copy, enable `scattered-invariant = "warn"` under `[tool.deslopy.lints]`.
Follow its list of direct assignments. Check for mutation through other paths before moving validation.
If the consumers need different policies, keep them separate.

## Establish the guarantee

1. Read existing records and project instructions. Preserve stable IDs. Treat old Markdown claims as candidates until checked.
2. Name the fact and its scope. Identify when it starts, when it ends, and what a counterexample breaks.
3. Trace construction, normal writes, recovery, deserialization, callbacks, and aliases. Check failure paths and concurrent readers where relevant.
4. Find the callers that need the fact. Keep validation where new data enters or a different trust boundary begins.
5. Write a public behaviour test that would fail on a counterexample. Exercise every writer and rejection path.
6. Make the smallest change that establishes the fact. Prefer one operation that validates and updates the state together.
7. Add a declaration and simplify the callers. Compare behaviour, including errors, before and after.

If a bypass remains, explain it and keep the necessary checks. Never grant permission solely to silence a finding.

## Record only what the code supports

Use the [working timeline](example/invariants.toml) as a starting point.
In [the implementation](example/timeline.py), booking rejects overlaps before changing the list.
The total can sum durations without sorting or merging intervals.
The [test](example/test_timeline.py) checks adjacent bookings, invalid input, and unchanged totals after rejection.

- Use `invariants.toml` in the project root or the relevant package. Give each record one unique table name.
- Write a short `statement`. Use `simplification` to name the operation the callers avoid.
- Use qualified Python symbols. `protects` lists fields for `writers` or `readers`, or classes for `constructors`.
- List only direct writers. A parser that calls a writer needs no permission of its own.
- Use `immutable_after = "__init__"` instead of `writers` for fields set only on the new instance.
- Omit unrestricted permissions. An empty permission list forbids everyone.
- To keep an operation out of a layer, put `forbidden_calls` in that layer's file. It applies below that directory.
- List affected functions or classes in `dependents`. Use `# relies on TL-1: reason` where an omission needs explanation.
- Use root-relative test IDs such as `test_timeline.py::TestTimeline::test_bookings` in `tests`. Run the tests separately.

## Review consumer work

Use the [schema](invariants.schema.json) for completion. Add `properties` only when all protected fields meet every claim.
In the [catalog](example/catalog.py), the loader rejects empty input, removes duplicates and sorts IDs.
The constructor stores an immutable tuple. [The tests](example/test_catalog.py) also change the original input.
Consumers can count IDs directly. A display that needs descending order must still sort.

Try the relevant warning under `[tool.deslopy.lints]` in a temporary copy.

| Claim | Warning | Check before simplifying |
| --- | --- | --- |
| `sorted` | `redundant-sort` | Preserve the result type and any necessary copy. |
| `unique` | `redundant-dedup` | Check equality semantics before replacing `len(set(ids))`. |
| `non-null`, `non-empty`, `positive` | `redundant-guard` | Exercise rejection and recovery at the writer. |
| `immutable` | `redundant-copy` | Check nested state, identity and custom copy methods. |
| `stripped`, `lowercase` | `redundant-normalization` | Match the writer's exact string operation. |

A field that cannot be reassigned can still hold mutable data.
A claim guides review. Never remove a check on the strength of a declaration alone.

## Review and verify

Run `deslopy --full` from the project. Check that the scan is complete. Also run the relevant behaviour tests.
Try a deliberate bypass in a temporary copy. Confirm that the intended rule reports the correct line.
A clean scan cannot prove the statement. Dynamic dispatch, escaped aliases, and external writers can bypass static analysis.

For permission changes, enable `invariant-weakening` against the review base and inspect each additional writer.
Use `invariant-bypass` and `unprotected-construction` to check aliases and direct allocation.
Treat `unused-permission` and `stale-dependent` as leads. Check callbacks before removing entries.
When revising a guarantee, review each dependent and test. Restore any checks the new guarantee cannot justify.
Report what became simpler, what enforces it, what you tested, and which gaps remain.
