# Design pattern trials

## Iterator

Look for methods that walk the same structure in the same order.
Match the initial node, queue operations, child lookup, and point where each method processes the node.
Reject different pruning rules, early exits, or visits that schedule children before processing the parent.

Three Jinja methods repeat a breadth-first walk.
A shared generator kept one queue and removed two lines, including the helper.
A temporary trial checked context, line numbers, environment, return identity, and template rendering.
The generator yielded each node before reading its children. This preserves the order when a caller changes a node.
[Jinja 3.1.6 tree operations](https://github.com/pallets/jinja/blob/3.1.6/src/jinja2/nodes.py#L206-L241)

The Iterator trial changed where Jinja keeps the traversal order.

```text
Before                              After
set_ctx         → own queue         set_ctx         ─┐
set_lineno      → own queue         set_lineno      ─┼→ _walk → one queue
set_environment → own queue         set_environment ─┘
```

## Adapter

Look for independent callers that test the same capability and translate the same arguments, result, and errors.
Count distinct branch locations. A nested function can make one branch look like two.
Suggest one translation function when callers need the same interface.

PyYAML has two byte constructors with identical bodies, including the decoder fallback and error translation.
One method alias removed 14 lines in a temporary copy.
Both YAML tags produced the same bytes, error messages, and error lines on five inputs each.
Here, reusing the existing method costs less than introducing an adapter class.
[PyYAML byte constructors](https://github.com/yaml/pyyaml/blob/6.0.4/lib/yaml/constructor.py#L297-L311)

## Strategy

In dnspython 2.9.1, `dns.inet.inet_pton` and `inet_ntop` both choose between `dns.ipv4` and `dns.ipv6`.
The first calls `inet_aton`. The second calls `inet_ntoa`.
The experimental `repeated-backend` check found this pair in a complete package scan.
It compares the mapping from constants to modules, independent of branch order.

The IPv6 call to `inet_aton` passes an extra argument.
In a temporary copy, one function returned the two converters. A wrapper kept that extra argument.
Nine cases gave the same results and errors, including a scoped IPv6 address and an unknown family.
The warning disappeared, but this version added four lines. For two stable choices, keep the original branches.
This example informed the design. It gives no estimate of precision on other projects.

## Abstract Factory

Find separate switches that select matching **families of constructors**.
For example, one backend choice selects both its reader and its writer in separate functions.
Resolve the constructed types and require the same selector and family pairing at each site.
Skip independent choices and projects that already pass the constructors together.
Try passing the constructors as values. Count the selection branches that disappear.
[Callable factories in Python](https://python-patterns.guide/gang-of-four/abstract-factory/)

## Results for the pattern checks

| Experimental rule | Result across seven packages | Result after the refactor |
| --- | --- | --- |
| `repeated-traversal` | One finding covered three Jinja methods | The shared iterator cleared it |
| `repeated-adapter` | One finding covered two PyYAML constructors | Reusing the decoder cleared it |
| `constructor-family` | No findings | The reader and writer fixture cleared after both used one table |

The constructor rule requires a shared setting and class names that show the family.
The package trial supplied no positive example for this rule.

## Trials of the first three experimental rules

Each run scanned an installed package in a fresh project, with all three rules set to `warn`.
The trial covered installed source files. Upstream test suites were outside its scope.

| Package | Repeated operation | Data clump | Unused return value |
| --- | ---: | ---: | ---: |
| Click 8.5.1 | 0 | 0 | 0 |
| Requests 2.34.2 | 0 | 0 | 0 |
| packaging 26.4 | 0 | 0 | 0 |
| Jinja 3.1.6 | 0 | 2 | 0 |
| urllib3 2.8.0 | 0 | 0 | 0 |
| Pillow 13.0.0 | 0 | 0 | 0 |
| PyYAML 6.0.4 | 0 | 0 | 0 |

Jinja's synchronous and asynchronous module builders both forward `vars`, `shared`, and `locals` through two calls.
The last function uses each value. Changing the public parameters would affect existing callers.
These findings establish the data flow. They give little reason to change that public interface.
[Jinja module builders](https://github.com/pallets/jinja/blob/3.1.6/src/jinja2/environment.py#L1375-L1444)

## Readiness for default warnings

A second trial scanned 4,598 Python files in 22 projects. The six rules produced 26 findings.
Each project ran once with all six off and once with all six set to `warn`.
The two scans reported the same keys for the existing rules in every project.

| Rule | Findings | Evidence and next test |
| --- | ---: | --- |
| `repeated-traversal` | 1 | Jinja's 909 tests passed before and after extraction. Find another traversal outside the projects used to design the rule. |
| `repeated-adapter` | 1 | PyYAML's suite passed before and after decoder reuse. Test another project's fallback, including arguments and exception behavior. |
| `unused-return-value` | 8 | Sphinx and both applications had findings. Reduce test-scan cost and keep coverage for aliases, callbacks, and external callers. |
| `repeated-operation` | 5 | Textual had two findings. Sphinx had three, including overlapping pairs from one three-call sequence. Report the complete operation once. |
| `data-clump` | 11 | Four findings start at public library APIs across Jinja, Werkzeug, and aiohttp. Try a narrower warning for internal interfaces with one identifiable concept. |
| `constructor-family` | 0 | Look for a merged change that replaced separate switches with one constructor table. Run the rule on both revisions. |

The PyYAML suite had 2,617 passes and ten skips on both runs. Both used the installed 6.0.4 C extension.
The Jinja and PyYAML suites ran against temporary source distributions.

In Sphinx, `BaseParser.assert_end()` already calls `skip_ws()`.
A warning that always recommends adding a method misses the simpler option.
Another Sphinx finding identified a private helper that returned the result of `importlib.reload`.
Keeping the call and dropping its result cleared the finding.
Focused checks confirmed one reload on success and preserved exception translation on failure.

On one application, repeated runs took 8.6–10.0 seconds with the six rules off.
With all six enabled, the runs took 21.2–21.4 seconds.
An isolated run with only `unused-return-value` enabled took 21.3 seconds.
Profile the name and attribute lookups in tests first. Repeat the timings with the same environment after each change.

### Proposed release criteria

- Select additional projects before changing a detector. Include libraries with public APIs and applications with their tests.
- Review each warning as useful, intentional, redundant, or incorrect. Record which edit a maintainer would make.
- For each rule, seek behavior-preserving fixes in two independent projects. Include one outside its development examples.
- Replay accepted refactors to find missed warnings. Record a negative example where similar code should remain separate.
- Check the exit status, baseline keys, and scan time. I suggest under 5% median overhead per rule, with a separate budget for the largest CI project.
- Promote one rule to `warn` in a release candidate. Use reports of bad advice and suppressions to decide its stable default.

The existing defaults generated 4,370 diagnostics in this sample.
`over-validation` accounted for 1,460 and `compat-shim` for 757.
Sample those findings across projects first. Volume identifies where review has leverage. It cannot establish false-positive rates.

Two existing errors warrant regression tests. Flask 3.1.3 supports Python 3.9 and branches on Python 3.10.
A Python 3.14 scan reported that guard as always true, even with `requires-python = ">=3.9"`.
Check version guards against the declared support range.
Click documents the `deprecated` parameter on `Parameter`. Its docstring triggered a finding that the class itself exists for old callers.
Distinguish documentation for a deprecation feature from a declaration that the enclosing class is deprecated.

### Sample and scope

The installed library snapshots were Jinja2 3.1.6, PyYAML 6.0.4, Click 8.5.1, Requests 2.34.2, packaging 26.4, and Pillow 13.0.0.
They also included urllib3 2.8.0, Flask 3.1.3, Werkzeug 3.1.9, Rich 15.0.0, Textual 8.2.8, and isort 9.0.2.
The remaining libraries were Pylint’s AST library (4.4.1), docutils 0.23.1, Sphinx 9.1.0, aiohttp 3.14.3, Pydantic 2.14.4, markdown-it-py 4.2.0, hatchling 1.33.0, and resolvelib 1.2.1. [Pylint’s AST library](https://pypi.org/project/astroid/4.4.1/)

Library scans used installed package contents with a temporary project configuration.
The application scans included tracked Python source, stubs, and tests from two application repositories.
They used each project's environment and dependency declarations. All scans used the quick build with history disabled.
This convenience sample measures warning volume. It leaves the number of missed opportunities unknown.

## Further Python patterns

These trials used temporary syntax probes on the 20 installed libraries listed above.
The historical comparisons used the changed Python files from two merged pull requests.

### Copy a dataclass with one change

Start with a local variable assigned directly from a dataclass constructor.
Look for a second call to the same constructor that repeats the original arguments and changes one field.
A merged refactor replaced an eight-argument constructor with `replace(proposed, manifest_sha256=...)`.
A probe found the adjacent constructors in the old revision and zero matches in the new revision.
It found zero matches in the 20 libraries.
This edit removed nine lines across the file. [Merged dataclass refactor](https://github.com/domenicomassafra/DichiarazioniPubbliche.it/pull/558/files)

A broader search found five constructors copying at least two named fields from one object.
Two Textual examples show why this signal alone gives bad advice.
With a subclass input, `Binding.make_bindings` produced base instances. Using `replace` produced subclass instances.
The second check set `Styles._updates` to 17. Its `copy()` reset the counter to zero. Using `replace` kept 17.

For a warning, resolve the exact class and map arguments to fields. Check for mutations and repeated side effects.
Start with generated constructors and ordinary fields. Cover custom initialization, omitted defaults, and subclasses with negative tests.
Python calls the constructor again during replacement. [Python dataclass replacement](https://docs.python.org/3.14/library/dataclasses.html#dataclasses.replace)

### Extract a context manager for temporary state

Django replaced manual window resizing with scoped helpers.
One test saved the size, changed it, and restored it in a `finally` block.
Another test file also changed window sizes. Its old code lacked the same cleanup block.
A probe following getter and setter calls found the first site before the change and none after it.
Neither this probe nor a search for repeated direct attribute restoration found matches in the 20 libraries.
[Django window-size refactor](https://github.com/django/django/pull/17360/files) · [PEP 343](https://peps.python.org/pep-0343/)

Trace the saved value back to the same receiver. Check which operations can fail during setup and cleanup.
Keep this as a research case until a second project shows repeated scopes with the same cleanup contract.

### Share repeated property access

Three classes had at least three matching setters after field-name normalization.
The clearest example was markdown-it-py. Nine properties read and wrote their matching dictionary keys.
A shared descriptor could put that storage rule in one place.
Each property also publishes its own type and documentation. Count the code needed to retain both before recommending extraction.
[OptionsDict source](https://github.com/executablebooks/markdown-it-py/blob/v4.2.0/markdown_it/utils.py#L92-L172) · [Python descriptor guide](https://docs.python.org/3/howto/descriptor.html#customized-names)

Flask provides a counterexample to matching setter bodies alone.
Its three setters assign private fields. Their getters also consult the active application and inherited properties.
Test class access, instance access, per-field documentation, and static types before treating a descriptor as a simplification.

### Find a repeated chain of handlers

Python's URL opener tries handlers in order. A result other than `None` stops the search. Exceptions propagate.
The request preprocessing stage runs every handler. Both stages iterate over handlers and have different contracts.
[Python URL opener](https://docs.python.org/3.14/library/urllib.request.html#openerdirector-objects)

For a Chain of Responsibility trial, find two functions that call the same handlers in the same order.
Require the same arguments, stopping test, fallthrough result, and exception behavior.
Include a successful handler returning `False` and a later handler with a visible side effect.
The standard library supplies a reference design. A merged extraction remains to be found for this candidate.

### Results from the four experimental checks

The CLI reported one finding across the 20 installed libraries. It grouped five boolean properties in markdown-it-py.
A typed descriptor removed 17 lines in a temporary checkout of version 4.2.0. The finding cleared.
All 981 upstream tests passed before and after the edit.
Checks through both the mapping and attribute interfaces preserved reads, writes, and property documentation.

The first descriptor passed the upstream tests, but ty inferred `Unknown | bool` for an instance read.
Annotating each descriptor field restored `bool`. For all five fields, ty accepted boolean writes and rejected string writes.
Class access returns the new descriptor. Callers that inspect `property.fget` would need a separate compatibility check.
[Original properties](https://github.com/executablebooks/markdown-it-py/blob/v4.2.0/markdown_it/utils.py#L92-L172)

The CLI reported the eight-field manifest constructor before the merged refactor. It reported zero findings after it.
Both Textual counterexamples stayed quiet. The state and handler rules had no findings in the library sample.
Django's historical example lives in tests, outside the production rule's scan.
The CLI fixtures cover reversed restoration arguments, reordered handlers, truth tests, and different fallbacks.
A separate runtime check verified that a false result skips the next handler and a handler exception propagates.

A separate syntax search inspected 22,710 installed Python files and 2,467 tracked files in nearby projects.
It looked for methods that seed a work list with `self`, remove one node, and extend the list with children.
Only Jinja had two matching methods in the same class. This leaves the traversal rule short of a second independent project.

### A second property trial

I selected python-pptx 1.0.2 for its typed accessors over XML. Its package had 196 property setters.
The CLI reported zero matches. Eleven string properties on `CT_CoreProperties` use the same read and write methods.
Each pair passes one literal XML key. The public property name can differ from that key.
The current rule searches for mapping subscriptions. It misses these accessors.
[python-pptx core properties](https://github.com/scanny/python-pptx/blob/v1.0.2/src/pptx/oxml/coreprops.py#L52-L190)

A temporary typed descriptor kept those methods and keys. It removed 49 lines, including the descriptor.
All 2,700 upstream tests passed before and after the change.
Pyright accepted string reads and writes and rejected integer writes for each field in both versions.
Class access now returns a descriptor. Compatibility with callers that inspect the original property remains unverified.

An extension could match identical getter and setter methods on the receiver.
Require each pair to use the same literal key, parameter order, and field type.
Keep the revision property as a negative example. Its setter checks the value and can raise an exception.

## 0.7.0 trials

I compared the quick build at `17f4882` with the new rules on the 22 projects above and 12 more packages.
The additional packages were chardet, cryptography, dill, dns, glances, mesonbuild, pygments, pylint, python_socks, sentry_sdk, solaar and ytmusicapi.
Each scan enabled the 15 existing experiments and disabled history. All 34 scans completed.

| Sample | Earlier `over-validation` findings | Remaining | Parameter checks removed | Attribute probes removed |
| --- | ---: | ---: | ---: | ---: |
| Original 22 projects | 1,273 | 1,041 | 139 | 93 |
| Additional 12 packages | 590 | 482 | 92 | 16 |

No other existing lint changed its keys. The refactor alone gave identical JSON on the original 22 projects.
I reviewed 12 removed findings per sample. Examples included a comparison method returning `NotImplemented` and optional visitor methods in Pylint.
Some checks protect input from external callers. Others can still be redundant if the project controls all calls.
The counts measure report volume. We lack labels for the full sample and cannot estimate precision from these totals.

The five new warnings found no matches in these projects. The CLI tests cover a positive example and exclusions for each.
A separate syntax search found two possible forwarding modules. One delegates to different targets and one wraps a native library.
Neither establishes that removing a layer would help. We need examples from maintainers before broadening these checks.

The existing Python experiments remain off. The 34 scans produced 15 data clumps, ten discarded results and seven repeated operations.
Three other checks found one example each, for traversal, adaptation and properties.
All six new data clumps in the second sample involved public DNS APIs. Changing those signatures can break clients.
The remaining Python experiments had no findings. The new sample supplies no second verified extraction for those checks.

A separate scan of 124 README files found eight late examples, seven badge groups and three promotional claims.
The other two README checks had no findings. The counts alone give no reason to change their defaults.

## Simplification trials

### Replay a change

Use Python 3.12 or later and a checkout that contains each commit and its first parent.
The interpreter must support the Python syntax in both revisions.

```sh
cargo build --profile quick --locked
python3 scripts/replay.py ../pytest --warn unused-parameter 537086ad6 166a857f3
python3 scripts/replay.py ../tinygrad --warn temporary-list 1732f1ba83d9481c2d3a510cfa8877b386c25414
```

Repeat `--warn` to enable more rules. Use `--binary` to compare builds and `--python` to select the project environment.
The script extracts tracked Python files, stubs, Markdown and reStructuredText into temporary directories.
It supplies a fresh configuration and disables history.
It keeps the target names of scripts and plugins from project metadata.
It stops on incomplete scans. Each JSON line gives the commit, parent, scan times, diagnostic counts and key changes.
Scan times exclude Git operations. Net lines count deletions minus additions across all `.py` files, including tests.

### Compare warnings with historical removals

The `overlap` field compares the rules selected with `--warn` against changes in production Python files.
It matches each primary diagnostic location to the start of a function, class or method.
It counts each location once. It excludes secondary locations and definitions outside the changed files.
A definition counts as removed when its name disappears across the changed files.
Method names include the class. Moving a definition can preserve its name. Renaming one can count as a removal.

- `precision` divides matching definitions by flagged definitions.
- `recall` divides matching definitions by removed definitions.
- `matched_lines` and `removed_lines` count source lines in the original definitions. Overlapping spans count once.

An empty denominator gives `null`. These scores measure agreement with a particular edit.
A maintainer can leave valid findings in place or remove code for reasons unrelated to the warning.

### Eight changes across four projects

I selected five simplifications, two controls and one behavior change. The table counts each commit once.
The tables record the original checks at `d76aeef`. The current `temporary-list` rule covers the tinygrad example.

| Project and change | Expected result | Observed result with all five checks | Net lines removed |
| --- | --- | --- | ---: |
| [pytest 537086ad6](https://github.com/pytest-dev/pytest/commit/537086ad65ad988772a6da30ace686c699473704) | Parameter overwritten before use | `unused-parameter` | 0 |
| [pytest 166a857f3](https://github.com/pytest-dev/pytest/commit/166a857f3a6375e72b9f4c65daf4d66f2e7d4ec7) | Control, the old code reads the parameter | No match | 16 |
| [tinygrad permute](https://github.com/tinygrad/tinygrad/commit/1732f1ba83d9481c2d3a510cfa8877b386c25414) | Three temporary lists | Three `redundant-conversion` findings | −3 |
| Application A | One boolean value at all calls | `dead-branch` | 40 |
| Application A | Inline a helper with several statements | Missed | 44 |
| Application A | Control, calls use both boolean values | No match | 3 |
| Application B | Inline a private helper | `single-use-abstraction` | 179 |
| Application B | Change which entries a mapping includes | `redundant-conversion` disappeared | −6 |

Four of five simplifications cleared matching findings. Both controls stayed clear.
With `dead-branch` off, `constant-argument` also found the boolean. Version 0.7.0 already flagged that parameter with `literal-flag`.
The mapping change also removed a temporary list. The behavior change prevents us from counting it as a verified simplification.

Count the lines for each edit separately. The private helper accounted for four lines, including two blank lines.
The boolean edit removed three lines from the function itself. The pytest edit saved no lines.
The tinygrad return statement grew by one line and eliminated three temporary lists.

The 16 scans took 43.1 seconds with 0.7.0 and 44.4 seconds with the five experiments on.
These totals come from one run per build. Repeat the trials before drawing conclusions about speed.

### Manual review

I enabled all experiments on the same 34 projects. Each new rule contributed five examples to the review.
I sorted by project and key, then sampled each rule with Python's `random.Random(73)`.
I counted a suggestion as useful if I could identify a local edit without an apparent interface or readability cost.

| Rule | Findings | Worth pursuing out of five | Reason to keep the other code |
| --- | ---: | ---: | --- |
| `constant-argument` | 81 | 1 | Public clients can choose other values. |
| `unused-parameter` | 195 | 3 | Implementations can share a calling convention. |
| `single-use-abstraction` | 8 | 3 | A name can explain time rounding or a URL constraint. |
| `dead-branch` | 5 | 0 | All five methods or functions expose options to possible external callers. |
| `redundant-conversion` | 16 | 5 | Check exception behavior before changing a comprehension. |

For example, Pydantic overwrites `obj` in `_resolve_self_type`. Its public `Color.as_named` can still need both fallback modes.
The sample gives each rule equal weight. The 12 promising edits are a review judgment. We did not apply or test them.
Keep these rules off by default. Try conversion edits in two independent projects first.
The five warnings introduced in 0.7.0 still had no matches on the 34 projects. Their defaults stay unchanged.

## Conversion trials

The original 16 findings all involved `tuple` around a list comprehension.
Replacing that list with a generator trades speed for possible memory savings.
Those suggestions now use the opt-in `temporary-list` rule.

### Changes in temporary copies

The table gives the test results before and after each edit. Each pair had the same outcome.

| Project | Edit | Tests |
| --- | --- | --- |
| Scour 0.38.2 | Remove `list` around two list literals in the SVG parsers | 264 passed |
| Hyperlink 21.0.0 | Remove the outer `tuple` when decoding user information | 132 passed, one Hypothesis health check failed |
| dnspython 2.9.1 | Remove three lists when constructing immutable record sets | 1,568 passed, 151 skipped with network tests off |
| Packaging 26.4 | Use a generator for the specifier tuple | 64,207 passed, 446 deselected by the project |
| Glances 5.0.0 | Use generators for two version tuples | 46 process and version tests passed, one HTTP status test failed |

Hyperlink's hostname strategy discarded too many inputs with its pinned dependencies and seed 73.
Its 119 tests outside the Hypothesis module passed on both runs.
Glances returned HTTP 400 to the test client on both runs.

The Packaging source explicitly favors the list for speed.
I timed `SpecifierSet` with three existing `Specifier` objects on CPython 3.13.14.
Across 11 alternating runs of 50,000 calls, median time rose from 915 to 1,201 nanoseconds per call.
Passing the tests alone gives insufficient evidence for that edit.

### Default warning

The narrower `redundant-conversion` warning found the three wrappers in Scour and Hyperlink. All three findings cleared after the edits.
The warning excludes calls that discard their result. For example, mypy deliberately uses `list([res])` to keep an object alive.
The check skips set and dictionary constructors. Hashing during iteration can change behavior.
For example, `dict(list(mapping))` consumes keys, while `dict(mapping)` copies entries.

The warning found no other examples in the original 34 projects or ten additional packages.
The additional sample contained attrs, pluggy, Black, pip-tools, mypy, coverage, SQLAlchemy, pyparsing, Django and Starlette.
The opt-in rule found 35 temporary lists in SQLAlchemy and 13 in Django.
These samples give limited evidence about how often the default warning will help.

I compared the quick build at `d76aeef` with the new defaults.
Each build had one warm-up scan and five measured scans per package. I alternated the order and disabled history.

| Package | Earlier median (s) | New median (s) |
| --- | ---: | ---: |
| pluggy 1.7.0 | 0.085 | 0.083 |
| Black 26.12.0 | 0.263 | 0.264 |
| mypy 2.4.1 | 1.149 | 1.201 |
| SQLAlchemy 2.1.10 | 2.632 | 2.606 |
| Django 6.1.4 | 1.363 | 1.355 |

## Deletion and forwarding experiments

I compared the quick build at `83ed972` with both checks enabled on the same 44 projects.
I disabled history. All scans completed and all earlier diagnostics stayed the same.
The scans took 29.0 seconds before and 29.5 seconds after in one run. Individual timings varied.

The 40 deletion candidates covered 558 definition lines. Two groups included an exclusive helper.
Two groups had names in tests. These counts measure review scope. They cannot establish how much code a maintainer can delete.
In Meson, the two module functions in `cmake.tracetargets` cover 18 lines.
Methods with the same names in `dependencies.framework` still have callers.

I replayed two pytest commits that removed unused functions. All three matching findings disappeared.
A separate application change removed public functions and methods. The private function check missed those deletions.

```sh
python3 scripts/replay.py ../pytest --warn deletion-candidate 491888333 40ed67888
```

No forwarding chain matched in the 44 projects. The CLI tests cover a chain across two modules and a shared target.
Keep both rules off while we seek more examples.

### Private methods, classes and modules

I repeated the 44 scans with the wider deletion check. All scans completed.
The original 40 groups remained. Four methods added 28 definition lines, for 586 lines in total.
No whole class or module matched. All diagnostics outside the two experiments stayed the same.

The first version reported 38 methods. Coverage.py and SQLAlchemy compute method names for dispatch.
Pygments calls methods in platform branches that the local type analysis could not resolve.
The check now skips classes with known dynamic lookup and protects unresolved private attribute names.
It also skips stubs, inherited interfaces and classes that the code passes around.

I removed one two-line method in a copy of an application. All 14 selected integration tests passed before and after.
The other three methods still need review. These scans cannot rule out callers outside Python.

I also changed two package copies to test the class and module checks.
I removed the import of `rich._extension` and the call to `_WrapASGI2` in Starlette.
Each report appeared after the edit and disappeared when I restored the reference.
These controlled edits test detection. They give no evidence that either package can drop that code.

### Reachability and abstraction trials

I replayed three commits per project. I first enabled `deletion-candidate` and `forwarding-chain` on `fa0de32`.
I then added `unreachable-subsystem` and `collapsible-abstraction` on the new build.
Both runs gave the same overlap counts.

| Project | Flagged definitions | Removed definitions | Matches | Matched lines | Removed lines |
| --- | ---: | ---: | ---: | ---: | ---: |
| pytest | 8 | 10 | 3 | 19 | 73 |
| tinygrad | 0 | 7 | 0 | 0 | 36 |
| Application A | 0 | 33 | 0 | 0 | 361 |
| Application B | 0 | 19 | 0 | 0 | 100 |
| Total | 8 | 69 | 3 | 19 | 570 |

The pooled precision was 37.5%. Recall was 4.3%. All three matches were private pytest functions.
The two new rules missed these historical removals. Many edits removed individual methods or public functions.

```sh
python3 scripts/replay.py ../pytest --warn deletion-candidate --warn forwarding-chain \
  --warn unreachable-subsystem --warn collapsible-abstraction 491888333 40ed67888 16546b734
python3 scripts/replay.py ../tinygrad --warn deletion-candidate --warn forwarding-chain \
  --warn unreachable-subsystem --warn collapsible-abstraction ddec76e9 d2aab659 374f7659
```

I also compared 44 projects with history off. The sample configuration omitted package metadata.
The first version let any launcher activate the entire repository. It reported 43 groups.
Restricting launchers to their own package trees and protecting special names reduced this to 30 groups.
The groups covered 1,790 definition lines. Library APIs in Pillow and Werkzeug show why these counts require review.
The abstraction check had no matches. Its end-to-end tests cover forwarding classes, factories and a private protocol.
All earlier diagnostics stayed the same. Keep both rules off by default.

### Public functions called by tests

I added `--warn test-only-function` to the same 12 replays. The five rules together gave these results.

| Project | Flagged definitions | Removed definitions | Matches | Matched lines | Removed lines |
| --- | ---: | ---: | ---: | ---: | ---: |
| pytest | 10 | 10 | 5 | 48 | 73 |
| tinygrad | 0 | 7 | 0 | 0 | 36 |
| Application A | 1 | 33 | 0 | 0 | 361 |
| Application B | 2 | 19 | 2 | 4 | 100 |
| Total | 13 | 69 | 7 | 52 | 570 |

The new check matched four more removals, including `generic_path` and `repr_pythonversion` in pytest.
Pooled precision rose from 37.5% to 53.8%. Recall rose from 4.3% to 10.1%.
These scores measure agreement with historical edits. The sample informed the rule design.

I also scanned Click, Flask and pytest with their tests.
Three pytest hooks appeared because the plugin manager calls them by name.
Protecting names declared with `@hookspec` removed those findings.
Two findings remained in pytest, two in Click and none in Flask.
Click exposes functions for external callers, including `add_completion_class`. Keep the rule off by default.

The 44 project samples produced 50 new warnings. Application B accounted for 43, including 33 in one directory tree.
Some samples omit tests or project metadata. All previous default diagnostics stayed the same.

### Unused public methods

I added `--warn unused-public-method` to the same 12 replays.
It found four more removals in Application A. They covered 11 lines across four classes.
The other projects gave the same results.

| Rules | Flagged definitions | Matches | Matched lines | Precision | Recall |
| --- | ---: | ---: | ---: | ---: | ---: |
| Previous five | 13 | 7 | 52 | 53.8% | 10.1% |
| With public methods | 17 | 11 | 63 | 64.7% | 15.9% |

All four matches came from one commit that informed the rule design.
Two additional pytest commits removed `Source.putaround` and `Source.isparseable`. Both had test callers, so the check stayed silent.

```sh
python3 scripts/replay.py ../pytest --warn unused-public-method 4a27d7d97 a7303b52d
```

The first pass flagged 49 methods in 44 project samples.
In coverage.py, a client builds a method name and looks it up on one of two possible parser types.
The check now protects both types. It also skips classes with several candidates.
These changes reduced the count to 15 and kept all four historical matches. Default diagnostics stayed the same.
Keep this check off by default. Libraries can have external clients and some samples omit tests.

### Public methods called by tests

I replayed the two pytest changes with `test-only-method`. Both changes informed the rule design.

```sh
python3 scripts/replay.py ../pytest --warn test-only-method a7303b52d 4a27d7d97
```

| Change | Methods flagged in changed files | Removed method | Matched lines |
| --- | ---: | --- | ---: |
| `a7303b52d` | 2 | `Source.isparseable` | 14 |
| `4a27d7d97` | 1 | `Source.putaround` | 12 |

The first scan also flagged `Source.putaround`. The next commit removed it.
Adding the rule to the original 12 replays left the overlap unchanged at 11 matches among 69 removals.

The 44 project samples produced nine warnings. Application B accounted for seven, including six in one directory tree.
One warning identified a wrapper that only tests called. Production code called a different method with the same name.
The rule skipped a dynamic command handler in mypy after deslopy traced lookups through `self.__class__`.
Default diagnostics stayed the same. Separate scans of Click, Flask and pytest with tests produced no warnings from this rule.
Keep it off by default. A package can ship test utilities that other projects use.

### Seven checks on 12 fresh projects

Keep all seven checks opt-in. Three of 12 warnings (25%) identified a clear cleanup.
Seven concerned compatibility or documented APIs. Two need a maintainer's decision.
This is a manual estimate of useful warnings. Seven warnings came from one project.

| Check | Warnings | Clear cleanups | Review |
| --- | ---: | ---: | --- |
| `unreachable-subsystem` | 1 | 1 | HTTPie has no callers outside a pair of help functions. |
| `deletion-candidate` | 3 | 1 | Trio marks one helper unused. MkDocs retains two deprecated functions. |
| `test-only-function` | 3 | 1 | Trio explicitly identifies a test helper. Two other functions need review. |
| `test-only-method` | 5 | 0 | MkDocs documents both classes for plugin authors. |
| `unused-public-method` | 0 | — | No estimate |
| `collapsible-abstraction` | 0 | — | No estimate |
| `forwarding-chain` | 0 | — | No estimate |

Count a warning when the source supports removal or a move to tests.
Count each group once. Check references, exports, tests and documentation before deciding.

- HTTPie's `to_help_message` calls `unpack_argument`. No other code mentions either name. Together they span 119 definition lines.
- Trio marks `_localhost_ip_for` unused. Its `get_pending_signal_count` docstring identifies a test helper.
- Trio tests its internal `deprecated_alias` utility. Typer tests the `raw_terminal` wrapper in its copy of Click.
  Neither project makes it clear whether to keep these utilities for future use.
- MkDocs deprecates `_sort_files` and `_filter_paths`. The default `compat-shim` check already reports both.
- The [MkDocs plugin API](https://github.com/mkdocs/mkdocs/blob/2862536793b3c67d9d83c33e0dd6d50a791928f8/docs/dev-guide/api.md)
  includes `File.url_relative_to` and four `Files` methods.
  Plugins can call `static_pages`, `media_files`, `javascript_files` and `css_files` outside the repository.

I selected the projects before scanning. Each copy included Python sources, tests, stubs and project entry points.
I skipped symlinks and disabled history. The scans covered 1,769 Python files and one stub.
I ran the defaults, then set each check to `warn` alone and all seven together.
All 108 scans completed. Each warning matched its individual run. Default diagnostics stayed the same.

| GitHub project | Revision | GitHub project | Revision |
| --- | --- | --- | --- |
| agronholm/anyio | [`ab0a88f80`](https://github.com/agronholm/anyio/tree/ab0a88f80c7cb4c0e55b7c30ecb8f998b16f3f75) | pallets/itsdangerous | [`672971d66`](https://github.com/pallets/itsdangerous/tree/672971d66a2ef9f85151e53283113f33d642dabd) |
| encode/httpx | [`e347fb5e9`](https://github.com/encode/httpx/tree/e347fb5e93b91f7cf63a575f595f33db8d90fe20) | pypa/build | [`acd4701f6`](https://github.com/pypa/build/tree/acd4701f6321b91023ed912f3719124413e0c376) |
| fastapi/typer | [`2af372f77`](https://github.com/fastapi/typer/tree/2af372f774cbd108a2c00a2511701beaa8101325) | pypa/pipx | [`cb46d6d8f`](https://github.com/pypa/pipx/tree/cb46d6d8f723da3457eac4b7e572b91d689ba338) |
| httpie/cli | [`5b604c37c`](https://github.com/httpie/cli/tree/5b604c37c6c67e18e7c3e9aee6c88a8c22b98345) | pypa/virtualenv | [`5362e107a`](https://github.com/pypa/virtualenv/tree/5362e107aef1e448cbb571badc23d8ceb7fe3632) |
| Kludex/uvicorn | [`f2f65902f`](https://github.com/Kludex/uvicorn/tree/f2f65902f0b8780bb9e404fb1998a47bc47c64c8) | pypa/wheel | [`f5ccd6db7`](https://github.com/pypa/wheel/tree/f5ccd6db79dd9f1de9497ddb72bc022583a5c51c) |
| mkdocs/mkdocs | [`286253679`](https://github.com/mkdocs/mkdocs/tree/2862536793b3c67d9d83c33e0dd6d50a791928f8) | python-trio/trio | [`057924cee`](https://github.com/python-trio/trio/tree/057924cee1e93bab18d2a1fb0ccb635d77611633) |

### Documented APIs and duplicate warnings

I repeated the trial with 341 Markdown and reStructuredText files from the same revisions.
I used the same inputs for the previous build (`3ff8024`) and the new build.
All 108 scans with the new build completed. Single checks and combined checks agreed.

| Result | Previous | With API declarations and duplicate suppression |
| --- | ---: | ---: |
| Experimental warnings | 12 | 5 |
| Clear cleanups | 3 | 3 |
| Need a maintainer's decision | 2 | 2 |
| Documented methods or duplicate reports | 7 | 0 |

Only MkDocs changed. The declarations for `File` and `Files` protected five methods.
The two `compat-shim` errors remained. The matching `deletion-candidate` warnings disappeared.
All default reports stayed the same.

The share of clear cleanups rose from 25% to 60% on this sample.
These examples informed both changes. Test on fresh projects before changing the defaults.

### Shared caller evidence and deprecations

I compared the same 12 revisions and documentation files with `f1dd216`.
The checks now share explicit exports, API declarations and entry points.
Only production calls support a claim that no caller passes `None`. A test can disprove it.

| Default findings | Before | After |
| --- | ---: | ---: |
| `compat-shim` | 64 | 43 |
| `over-validation` | 101 | 98 |
| `literal-flag` | 27 | 15 |
| All checks | 523 | 487 |

Trio explicitly re-exports both socket reset functions. Its tests pass `None` to both.
Typer describes how to render a deprecated command in its help text. That description no longer triggers an error.
The explicit `deprecated=True` decorator on its example command still does.

I checked the seven experimental path rules, `compat-comment`, `repeated-backend`, `constructor-family` and `repeated-handler-chain`.
The path rules kept their five warnings. The comment check found three compatibility modules in virtualenv.
The three design pattern checks found no matches in this sample.
These counts measure changes in reports. They do not measure precision.

## Design checks and their inverses

For the first trial, I ran the twelve proposed design checks and `empty-context-manager` on the [same 12 revisions](#seven-checks-on-12-fresh-projects).
I used one default scan, one combined scan and thirteen individual scans per project.
All 180 scans completed. The individual checks agreed with the combined run. The default diagnostics stayed unchanged.
These snapshots had history disabled. They test that `change-coupling` stays quiet without Git evidence.

| Project | Findings | What repeated |
| --- | ---: | --- |
| Uvicorn | 6 | Five cleanup sequences and one group of arguments |
| HTTPX | 2 | Translation of zlib and Brotli exceptions into decoding errors |
| pipx | 2 | Options passed to a function and a constructor |
| Other nine projects | 0 | No matches |

The HTTPX check grouped three simple zlib handlers. A fourth handler retries the operation, so it stayed separate.
The pipx retry passes the same options twice. Passing the entire configuration can introduce an unwanted dependency.
Check the direction of the dependency before changing the signature.

### Uvicorn cleanup trial

Two WebSocket implementations each cancel and reset a close timer in three methods.
In a temporary copy, I extracted one method per implementation.
Each method returned whether it cancelled a timer.
One caller used that result to close the transport only when a timer existed.

Both timer findings disappeared. The other three cleanup findings stayed.
The change added one line per implementation.
The same 44 selected upstream WebSocket tests passed before and after. The test runner skipped 22 cases in each run.
The selection covered pending closes, connection loss, close handshakes and shutdown.
A smaller number of cleanup sites can help when the protocol changes. It does not guarantee a shorter implementation.

### HTTPX error translation trial

I used a temporary copy of HTTPX and one context manager that accepts an exception type.
It translated errors in three zlib handlers and two Brotli handlers. The separate zlib retry kept its original logic.
Both findings disappeared. The change saved one line, including the import and helper.

I ran the upstream decoder tests with the project's pinned `chardet==5.2.0`.
All 40 tests passed before and after. With `chardet==7.7.0`, both versions failed the same two encoding tests.
I did not measure the runtime cost of adding a context manager to the decoding path.

### History and ownership

I also scanned two application snapshots with complete Git histories and pytest with a shallow history.
The application scans included their bundled code.

| Sample | Findings | Checks |
| --- | ---: | --- |
| Application A | 6 | Three argument groups and three shared constraints |
| Application B | 18 | Fifteen argument groups, one cleanup, one misplaced operation and one nested construction |
| pytest | 0 | No matches |

Six of the thirteen checks reported 34 findings across these 15 projects.
No history check reported a pair in these scans.
The Git test project exercises repeated edits, unrelated functions in the same file and edits to only one side.
It also checks that disabling history removes the finding.

Keep these checks opt-in. The package trials measure report counts and agreement across configurations.
They do not establish how many suggestions improve the design.

### Precision review across 57 projects

I scanned the same 15 projects and added 42 package snapshots from earlier trials.
I compared all thirteen checks before and after tightening five rules.
The extra packages had history disabled. Some snapshots omit tests and package metadata.

| Check | Before | After |
| --- | ---: | ---: |
| `unpacked-object` | 72 | 5 |
| `repeated-error-translation` | 20 | 8 |
| `repeated-cleanup` | 6 | 6 |
| `scattered-invariant` | 3 | 3 |
| `feature-envy` | 2 | 1 |
| Other eight checks | 5 | 5 |
| Total | 108 | 28 |

On the original twelve packages, all 180 scans completed again. The individual checks agreed with the combined scan.
The 487 default diagnostics stayed unchanged.

- The pipx calls would introduce dependencies on higher layers. The check now requires an existing dependency.
- Black copies fields into another instance of the same type. A copy alone no longer qualifies.
- Rich passes settings that other callers can omit. The check now requires the same fields for required parameters.
- Pydantic already uses a shared exception factory. The check now looks for direct construction.
- Docutils checks modules against a protocol. Moving the check to that protocol would leave the modules without an implementation.
- All five Uvicorn cleanup findings and both HTTPX translation findings remained.

The remaining argument groups occur in attrs, mypy, packaging and two modules in application B.
In packaging, 14 calls build a comparison key from six fields.
The implementation avoids property access for speed. Measure the runtime cost before changing that code.

The counts measure how often the rules report. They cannot show how many useful findings the filters exclude.

### attrs argument trial

Two builder methods in attrs 26.1.0 passed the same eleven fields to `_make_init_script`.
An upstream test calls the helper with separate values.
In a temporary copy, I kept the helper signature and put the call in one builder method.
Each caller supplied only the flag that selects the initializer.

The change saved ten lines. Only the `unpacked-object` warning disappeared.
I ran the upstream test suite before and after the change on Python 3.13.
Each run had 1,380 passes, five skips and one expected failure.
