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
