# Lints

What each lint finds, and what it misses. The [README](../README.md#lints) gives the default
level of each.

## Project invariants

Use `invariants.toml` to keep an operation at one boundary.
For example, booking checks for overlapping slots. Every query can then sum their durations directly.

```toml
[TL-1]
statement = "Accepted slots have positive duration and never overlap."
protects = ["timeline.Timeline._slots"]
writers = ["timeline.Timeline.__init__", "timeline.Timeline.book"]
dependents = ["timeline.Timeline.busy"]
tests = ["test_timeline.py::TestTimeline::test_bookings"]
simplification = "Busy time is the sum of durations. Queries need no interval merge."
```

Try the [example project](../skills/invariants/example) with `deslopy --full` and `python -m unittest` in that directory.
A new method that calls `self._slots.clear()` triggers `invariant-write`.
A bug in the overlap calculation belongs in the behaviour test.
Keep checks at input boundaries, including loading from storage.
Trace other writers and run the tests before simplifying a consumer.

### Where to put a record

The normal project scan reads files named exactly `invariants.toml` under the project root.
The usual ignore rules apply. The scan skips virtual environments.
A package can have its own file without a root file.
Keep each record in one place. Package declarations add constraints to the project.
All applicable records must hold. An inner declaration cannot relax an outer permission.

- A field or class restriction follows the symbol across the project, including callers outside the package.
- A call ban applies to callers in the declaring directory and its descendants.
- A scoped run reports code violations in the selected package or module. Run the whole project to check the records.
- The checks apply to production code. Deslopy uses test files to locate the listed tests.

Use one table per invariant. IDs accept ASCII letters, digits, hyphens, and underscores.
Use dotted names as Python imports them. Omit `src` when it only holds packages.
A short name such as `Timeline.book` must identify one item in the project. Qualified names take precedence.
Use the defining symbol even when consumers import it under an alias.

| Key | Meaning |
| --- | --- |
| `statement` | Required text about the guarantee and its lifetime. |
| `simplification` | Optional text about the code the guarantee removes. Diagnostics include it. |
| `protects` | Fields for access rules, or classes for construction rules. |
| `properties` | Optional claims about every protected field. Use with `writers` or `immutable_after`. |
| `writers` | Functions or methods that can update the fields. Include explicit initializers. |
| `readers` | Functions or methods that can read the fields. Include writers that also read them. |
| `immutable_after` | Only `"__init__"`. Allow writes to the new receiver in its class's initializer. Use instead of `writers`. |
| `constructors` | Functions or methods that may directly construct the protected classes. |
| `forbidden_calls` | Project functions, methods or classes that this directory cannot call. |
| `dependents` | Optional project functions, classes or methods to review when the guarantee changes. |
| `tests` | Root-relative test IDs such as `tests/test_cart.py::test_total` or `tests/test_cart.py::TestCart::test_total`. |

Use arrays of strings except for `statement`, `simplification`, and `immutable_after`.
Omit an unrestricted permission. An empty permission list denies that operation to everyone.
A record needs a field restriction, a construction restriction, or a call ban.
Separate field and class restrictions into different records.
Malformed TOML, unknown keys, and invalid combinations stop the scan with exit status 2.

### Access and construction

```toml
[PRICE-1]
statement = "Each price has a fixed currency."
protects = ["shop.price.Price.currency"]
immutable_after = "__init__"
tests = ["tests/test_price.py::test_currency"]

[PRICE-2]
statement = "The factory checks amounts before it creates a price."
protects = ["shop.price.Price"]
constructors = ["shop.price.parse_price"]
tests = ["tests/test_price.py::test_invalid_amount"]
```

- `invariant-write` checks direct assignment, deletion, augmented assignment and indexed updates.
  It also checks common built-in list, dictionary, set and byte array mutations.
- `invariant-read` checks direct field loads. The check treats a detected mutation as a write.
  A separate read in the same statement still counts.
- `immutable-field` applies the write check outside initialization.
  An annotation without a value and a dataclass field declaration are declarations.
  Generated assignments and the runtime order of calls remain outside the analysis.
- `invariant-escape` warns when code directly returns a protected mutable built-in container.
  A caller could update it without going through a writer. Consider returning an immutable value or a snapshot.
- `invariant-construction` checks direct calls of the protected class, including `cls()` in a class method.
  A type annotation alone has no effect.

Deslopy checks literal-name calls to the built-ins `getattr`, `setattr`, and `delattr` when it resolves the receiver.
It cannot trace every alias, mutation through a returned object, reflective access, external client, or native extension.
The checks cannot prove a semantic guarantee such as sorted order or a successful validation on every path.

### Forbidden calls

For example, put this record in `src/shop/views/invariants.toml` to keep parsing out of rendering code.

```toml
[VIEW-1]
statement = "Views receive prices that the service has already parsed."
forbidden_calls = ["shop.price.parse_price"]
tests = ["tests/test_views.py::test_price_display"]
```

`forbidden-call` checks resolved calls in this directory tree. The service can still call the parser elsewhere.
The target must be a project symbol. A comment, import, or reference alone does not trigger this rule.

### Record checks

- `duplicate-invariant` reports repeated IDs across files. TOML rejects a repeated table within one file.
- `stale-invariant` reports an ambiguous, missing, or unsuitable project symbol.
- `unchecked-invariant` warns for missing tests or an empty test list.
  It looks for a function or method whose name starts with `test` in the named test file.
  It does not run tests, evaluate commands, or check coverage.
- `unknown-invariant` reports a comment such as `# relies on TL-1: no double counting` when that ID is absent.
  The marker is optional. Deslopy checks markers when the project declares at least one invariant.

Use the normal lint levels, baselines, and output formats.
To check TOML-only changes in pre-commit, override the hook's file selection with
`types: [file]` and `files: '([.]py$|(^|/)invariants[.]toml$)'`.
Run a full scan in CI to cover deletions too.

### Experimental invariant checks

Each check starts off. Choose the checks you need in `pyproject.toml`.

```toml
[tool.deslopy.lints]
scattered-invariant = "warn"
redundant-sort = "warn"
redundant-dedup = "warn"
redundant-guard = "warn"
redundant-copy = "warn"
redundant-normalization = "warn"
unused-permission = "warn"
stale-dependent = "warn"
invariant-bypass = "warn"
unprotected-construction = "warn"
invariant-weakening = "warn"
```

Start with [scattered-invariant](#scattered-invariant) to find repeated checks before you declare a guarantee.
Review the writers it names. Only move checks that apply to all valid instances.

The [catalog example](../skills/invariants/example/catalog.py) puts validation in a loader.
It rejects empty input and creates an immutable tuple of sorted, distinct IDs.
The [tests](../skills/invariants/example/test_catalog.py) check the public behaviour after a caller changes the original input.
The [declarations](../skills/invariants/example/invariants.toml) restrict construction and assignment separately.

```toml
[CAT-2]
statement = "Every loaded catalog has a nonempty, sorted tuple of distinct IDs."
protects = ["catalog.Catalog._ids"]
immutable_after = "__init__"
properties = ["sorted", "unique", "non-empty", "immutable"]
tests = ["test_catalog.py::TestCatalog::test_ids"]
simplification = "Count the IDs directly and read the first ID without sorting."
```

| Lint | Declared property | Consumer operation to review |
| --- | --- | --- |
| `redundant-sort` | `sorted` | `sorted(self._ids)` without options. Preserve the result type and copy if needed. |
| `redundant-dedup` | `unique` | `len(set(self._ids))` when the field already has distinct elements. |
| `redundant-guard` | `non-null`, `non-empty`, `positive` | An early return or raise after `x is None`, `not x` or `x <= 0`, respectively. |
| `redundant-copy` | `immutable` | `copy.copy(x)` or `copy.deepcopy(x)`. Check identity and nested values. |
| `redundant-normalization` | `stripped`, `lowercase` | `x.strip()` or `x.lower()` with no arguments. |

Here `x` means a direct field access. Properties describe values after a writer finishes.
The linter cannot prove them. A field set once can still hold a mutable list.
Check every claim with behaviour tests. Keep validation where data enters.
The five suggestions require a complete project scan. They skip the record's writers.
A detected unauthorised write or mutable escape blocks suggestions for that record.

- `unused-permission` looks for a listed writer, reader or factory with no matching access across the protected symbols.
- `stale-dependent` follows project references through helpers. It warns when no path connects a dependent to a protected symbol.
  Both checks require a complete project scan. Review callbacks, external access and dynamic dispatch before deleting entries.
- `invariant-bypass` checks a single local alias of a protected mutable container for a mutation or return.
  It skips ambiguous bindings and aliases of aliases.
- `unprotected-construction` checks direct `__new__(Class)` calls outside the factories. It cannot trace arbitrary deserializers.
- `invariant-weakening` compares the current declarations with Git `HEAD` on a whole project scan.
  It checks added permissions, removed restrictions, dropped properties and missing IDs in files that still exist.
  It compares names as written. Review renames and moves. It skips new files, absent files and projects without Git history.
  To compare a committed change, set `invariant-base = "origin/main"` under `[tool.deslopy]` and fetch the base in CI.
  An explicit revision must resolve. Setting `history = false` disables the comparison.

For editor completion, associate `invariants.toml` with the [JSON Schema](../skills/invariants/invariants.schema.json).
The schema ships with the skill. Deslopy also checks symbol resolution and suggests unambiguous spelling corrections.

## Limits

A project sets each limit in its `pyproject.toml`, under `[tool.deslopy.limits]`:

```toml
[tool.deslopy.limits]
held-in-mind = 7
wall-of-text.paragraph-words = 100
```

| Limit | Default | What it is |
| --- | --- | --- |
| `held-in-mind` | 5 | What a reader holds in mind at once, from 3 to 9. Notes and pictures list no more. |
| `shown` | 5 | The number of ranked text reports to show. A field group counts as one report. |
| `wide-directory.members` | 15 | The most files and directories in one directory. |
| `long-file.lines` | 2000 | The most lines in one file. |
| `shallow-module.break-even` | 1 | How many times what a package shows it must hide. |
| `wide-class.attributes` | 15 | The most attributes that `__init__` sets up. |
| `copied-override.statements` | 3 | The fewest statements that two overrides repeat, to be a copy. |
| `repeated-switch.functions` | 2 | The fewest functions that switch on the same kinds. The methods of one class, and the functions of the module that defines the kinds, count once. |
| `repeated-switch.coverage` | 50 | The share of an enum's members, in percent, that a switch tests at least. |
| `repeated-switch.classes` | 3 | The fewest classes that a switch on types tests. |
| `repeated-switch.values` | 2 | The fewest enum members or strings that a switch tests. |
| `parallel-hierarchy.pairs` | 3 | The fewest kinds that two hierarchies share, to be parallel. |
| `pass-through-parameter.functions` | 3 | The fewest functions in a row that hand a parameter on without a use. |
| `coupling.min-commits` | 3 | Fewest joint commits for a module pair in `--coupling`. |
| `coupling.max-files` | 12 | Most non-test Python files in a commit for `--coupling`. |
| `history.months` | 12 | How far back, from the last commit, the history counts changes. |
| `wall-of-text.paragraph-words` | 80 | The most words in a paragraph. |
| `wall-of-text.paragraph-sentences` | 6 | The most sentences in a paragraph. |
| `wall-of-text.stretch-words` | 200 | The most words with nothing to scan between them. |
| `wall-of-text.short-item-words` | 25 | The most words in a list item that a reader scans. |
| `wall-of-text.item-sentences` | 3 | The sentences that make a list item a paragraph. |
| `wall-of-text.long-items` | 3 | The items that are paragraphs that make a list of paragraphs. |
| `wall-of-text.cell-words` | 40 | The most words in a table cell. |
| `wall-of-text.cell-sentences` | 2 | The most sentences in a table cell. |
| `wall-of-text.heading-commas` | 3 | The commas outside parentheses that make a heading a list. |
| `wall-of-text.comment-words` | 120 | The most words in a paragraph of a comment or a docstring. |
| `repeated-pitch.words` | 12 | The fewest words in a repeated sentence. |
| `section-bloat.sections` | 5 | The fewest adjacent short sections at one heading level. |
| `section-bloat.words` | 15 | The most words in a short section. |
| `buried-quickstart.words` | 250 | The most words before the first example. |
| `badge-soup.badges` | 6 | The most badges in one group. |

Five in mind is between Miller's seven, plus or minus two (1956), and the four chunks that later
work finds (Cowan, 2001).

## Scope

`deslopy pkg.mod` reports what the package or module holds: a class, an interface or a switch
written in it, a circle or a directory inside it. The code outside it still counts as a user,
but the sites in the scope come first. What a finding needs of its own, as the one
implementation of an interface or each switch of a repeated switch, must be in the scope too.

## How deslopy reads Python

ty parses each file, resolves each name to its definition, and infers types. deslopy turns that
into a model of packages, modules, things and references, and deslop-please's rules read it.

- A package is a top-level import name, below the project's root or a `src` directory. Its modules
  are its subpackages and files.
- A thing is a class with its methods and attributes, a function, or a module variable. An
  attribute is a name that a class body assigns, or a method assigns on `self`. A subclass has the
  attributes of its bases.
- A reference is a name or an attribute that ty resolves, through imports and aliases. String
  annotations and `TYPE_CHECKING` imports count. `import` statements do not.
- Reading an immutable value leaks nothing: a number, a string, `None`, a function, an enum member,
  a frozen dataclass, a named tuple, a tuple or a frozenset of these, or a copy (`.copy()`,
  `list(x)`). A write, or any use of a value that can change, leaks the attribute.
- Reading a value through a read-only type leaks nothing: an attribute or a property typed
  `Mapping`, `Sequence`, `AbstractSet` or `Collection`, in the class body or on `self`. The type
  checker stops a write.
- The module that defines a class, and each module that defines a subclass of it, are insiders
  of the class. Dunder and `@override` methods are not part of an
  interface.
- Forwarders and accessors, properties and lambdas included, add nothing. deslopy sees through
  them.
- Test code (`tests`, `test_*`, `*_test`, `conftest`) adds no production definitions or references.
  The layout checks count test files. Some checks use test calls separately.

## History

deslopy ranks the findings of each lint by the commits of the last `history.months` that changed
their code. For `repeated-switch`, it also counts the commits that add a kind and those that add
switch code, and says which grows. A fix adds commits too, so:

- By default, history ranks existing findings. The optional [change-coupling](#change-coupling) check also uses history to find related edits.
- It counts growth, not change. A moved class is not a new kind, and a moved switch adds nothing.
- A kind comes in any file. Switch code is only in the files of the finding's switches: a test of
  the same name in other code, such as `"weight"`, is another design.
- A switch that ends in `assert_never` is the fix for growing switches, and is not reported.

## Module coupling

`deslopy --coupling` reviews Python file pairs. The [change-coupling lint](#change-coupling) checks individual functions.
The review requires a complete scan and Git history. It respects `history = false` and the shallow clone policy.
Use `--days 7` for the last week from today. Otherwise, the report uses `history.months` from the last scanned commit.

A pair needs a resolved reference in the current code and at least three joint commits by default.
A package or module argument keeps a pair if either file is in scope.
The report counts commits reachable from HEAD, excluding merges.
It skips commits that touch more than twelve non-test Python files by default.
It follows Git renames even in skipped commits. A pure rename contributes to the file limit only.
A new file at an old path starts a new count.
The scan follows Git date order, with children before parents. Rename tracking is approximate.
Git can miss large rewrites. Parallel branches that keep using an old name after a rename can lose edits.

### Read the report

```text
src/orders/pricing.py (7) + src/orders/shipping.py (5): 4 of 8 commits together
  src/orders/shipping.py:18 → orders.pricing.quote
```

Seven commits changed pricing. Five changed shipping. Four changed both, so eight changed either file.
The rank is the joint count times the share of commits that changed both files.
Here the rank is 4 × 4/8 = 2. A file with many unrelated edits gets less weight.
Ties favor more joint changes, then alphabetical paths.

Inspect the reference and the joint edits. A migration or rule registration can explain a high rank.
Check if one module could own a decision now spread across both.
The report shows the first `shown` pairs. Use `--full` for all pairs or `--json` for a JSON array.
Each JSON row has `files`, their respective `edits`, the `joint` count, `sessions` or null, an `example` and the joint `commits` by hash.

### Optional session counts

Use `--co-reads pairs.json` with `--coupling` to restrict the report to pairs that agents inspected together.
Supply a JSON array with one row per unordered pair.

```json
[["src/orders/pricing.py", "src/orders/shipping.py", 5]]
```

Use project-relative paths with forward slashes and a positive integer count.
Count each session once when it reads both files in the same or adjacent commands.
Match the branch and time window to the Git scan. Deduplicate sessions copied between hosts.
Deslopy reads the supplied counts only. It cannot verify their source or time window.
It rejects duplicate pairs and reports paths outside the scan on standard error.

With counts, the rank is the smaller of sessions and joint commits times the same joint share.
The review has no lint level. A complete review exits with 0 even if it finds pairs.
An incomplete scan exits with 1. Invalid input or unavailable history exits with 2.

## module-cycle

Sibling modules that use each other in a circle.

- A package counts as one module among its siblings: what its modules use is what it uses.
- A package in a circle can hold two layers: modules that the circle only uses, below it, and
  modules that only use the circle, above it. The report names them. Moving one layer out of the
  package cuts the circle through it.

## tangle

Things that know each other in a circle, across modules or more than `held-in-mind` of them.

For large tangles and module cycles, deslopy tests the dependencies shown in the report.
It removes each one in turn and measures the largest group that still contains a cycle.
When a cut shrinks that group, the picture starts there. The report gives its location and the predicted effect.

## field-leak

Code outside a class that works on an attribute the class guards. A class guards the attributes
that a method of its own uses together with an attribute that the class keeps to itself, in the
method or in the methods of the class that it calls: the method keeps them in step. What other
methods keep does not change this. Code outside is
code outside the module that defines the class, and outside the modules that define its
subclasses: a module hides what it defines.

- An attribute that only construction sets and no method uses is the class's interface: the
  collaborators that a context object hands out. A property of a frozen class uses nothing that
  can change, so a frozen record with derived properties guards none of its fields.
- A method can copy an immutable field directly into a returned dictionary value or a new instance
  of its class. That copy alone does not guard the field. A calculation that uses the field can
  still guard it.
- A method that calls along two attributes, `self.shared.pool.take()`, reaches into another
  object. It is a use of that object's attribute, not a forwarder.
- Compiled types such as `torch.dtype` have no source that shows them immutable. List them in
  `immutable` under `[tool.deslopy]`, as `package.Class`, with handles that their users act
  through, such as a CUDA stream. A class matches by its name and the package that defines it.
  The list replaces the default: `numpy.dtype`, `torch.cuda.Event`, `torch.cuda.Stream`,
  `torch.device`, `torch.dtype`.
- Where ty knows a receiver only in part, as `Unknown | Queue`, a read counts by the part that it
  knows.
- Attributes that code makes at run time (`setattr`, `__getattr__`) are not seen.
- Code that only reaches through an attribute to the members of an object of the project,
  `holder.part.method()`, or hands that object to a call, `f(holder.part)`, is `navigation`, not
  a leak. Handing on a container, `f(queue.items)`, is a leak: the call can change it.
- Reading a field of a value class, a frozen dataclass or a named tuple, leaks nothing, whatever
  its type: nothing can assign it.

When several fields have the same lint and owner, the text report groups their access sites by client module.
Each field shows the client's count and the total when other clients also use it.
By default, each field lists up to `held-in-mind` locations per client. Use `--full` for every grouped location.

## navigation

Code outside a class that reaches through an attribute the class guards to the members of the
object it holds, `estimator.selector.select(op)`, or that hands the object to a call,
`plan(estimator.selector)`. The object is of a class of the project, which
guards its own attributes, so this is no leak. But the code depends on how the holder is put
together. Take the part as the parameter.

- An attribute that code outside also works on is a `field-leak`, and only that is reported.
- An attribute whose value can be `None` or a union is not a part: reaching through it is work.
- An attribute that holds a container, a list or a dict, is no part: handing it on is work.
- A write of the attribute, `holder.part = other`, is work.

## shallow-module

A package that shows more than `held-in-mind` functions and hides no more than it shows.

## wide-directory and long-file

A directory of more than 15 Python files and directories, and a file of more than 2,000 lines.
Test code counts.

## compat-shim

This check reports explicit deprecation markers.

- A function or class uses `@deprecated` or a decorator with `deprecated=True`.
- A call to `warn` uses `DeprecationWarning`, `PendingDeprecationWarning` or `FutureWarning`.
- A docstring starts with a label such as `Deprecated.`, `Deprecated:` or `Soft-deprecated,`.
  Markdown block quotes and a Sphinx `.. deprecated::` directive also qualify.

The check matches names in the source. A warning can apply to one argument.
Check the support period before removing an API.

## compat-comment

This experimental check defaults to off. It looks for compatibility notes on declarations.
It reads the comment directly above a declaration or the first line of its docstring.
For example, `# For backward compatibility` above an alias qualifies.
An explicit deprecation takes precedence over a note on the same declaration.

## over-validation

A check for what the project always has:

- a parameter that lets in `None`, which no call in the project passes;
- a result that lets in `None`, which no `return` gives: each caller's check for `None` is dead;
- a check whose answer the types give: a comparison, `isinstance`, `issubclass` or `callable` that
  ty finds always true or always false;
- `hasattr`, or `getattr` with a default, on a class of the project, which says itself what it
  has;
- a guard against `ImportError` of a module that `[project] dependencies` requires.

What it misses:

- It counts production calls that ty resolves. A resolved test call that passes `None` can rule out a parameter finding.
  A test alone cannot establish that a parameter never receives `None`.
- A result qualifies only when ty can rule out an implicit return. A context manager can suppress an exception.
- It does not report a function that code hands around, that a decorator wraps, or that a
  method of the same name can stand in for.
- It does not report a package's interface, which is what its `__init__` imports. Callers
  outside the project can pass None to it.
- It also skips signature and type checks for public APIs in a literal module `__all__`.
  This includes imported aliases and public methods of exported classes.
- The same protection applies to [documented APIs](#documented-apis), project entry points and explicit re-exports such as `from api import load as load`.
- A parameter check can guard an external input. The rule skips public parameters without a known caller.
  It also skips a parameter if a call can supply `None` or an unknown value.
- An annotation alone does not create a field. The rule looks for direct assignments in the class or its constructor.
  It skips lazy fields, subclass hooks, special attributes and names changed by `setattr` or `delattr`.
  A `getattr` call with a `None` fallback can also look for an optional extension.
- It does not read `hasattr` on a `Protocol`, on a class with `__getattr__`, or on a class with a
  base outside the project.
- An import guard is reported when all that it imports comes from distributions that
  `[project] dependencies` requires on all platforms. The environment's `RECORD` files give
  their modules, as `pyyaml` holds `yaml`.
- A guard of the project's own module is not reported: that module can import an extra.
- A check is not reported when it compares a constant, as `MODE == "fast"`: that is a switch.
  Nor is a check of a parameter that lets in `None`, a check in code that ty finds never runs,
  or an identity other than `is None`.
- A check in an `except` or `finally` clause of a name that its `try` assigns is not reported:
  an exception can stop the `try` before the assignment.
- A check holds when a value breaks its type, for example JSON that a cast gives a type. Fix
  the type, or check the value once where it enters the project.

## comment-noise

A comment that does not say what the code means:

- a label in parentheses that no source defines: `(S7)`, `(design.md §4)`;
- decision history: `decided by the user`, `(Ana, 2026-11-13`;
- a comment that only names the line under it.

It reads comments, so it can be wrong: `(S3)` can be the storage service. Allow those.

## lone-interface

An abstract class or a `Protocol` that one class of the project implements. It warns, because an
interface can be an extension point that nothing uses yet.

- It finds a protocol's implementers with ty: classes whose instances ty finds assignable to the
  protocol, and that define one of its members.
- A protocol that no class of the project implements describes code outside it, and is not
  reported.
- A seam is not reported: an interface whose implementation's module uses, at some remove, a
  module that names the interface. That module cannot import the implementation in its place
  without a circle, so the interface keeps a lower layer from knowing a higher one.

## temporal-interface

A class whose public method fails until another public method sets an attribute, or once it
has. Its callers must call them in an order.

- It reads attributes that `__init__` sets to `None`, and methods that `raise` or `assert` on
  them. A flag such as `self.started = False` is not read.
- Private and dunder methods, a method that `__init__` calls, and a method that calls the setter
  itself make no order.
- An attribute that a method sets back to `None` is a phase. A method that fails once it is set
  works again after the reset, so it makes no order.
- Overrides of a base class's methods are hooks: the base's caller calls them in its own order. A
  hook that fails until another hook sets the attribute is not reported. An override is a
  method that a base class of the project defines too, or that `@override` marks.

## literal-flag

A boolean parameter that the function branches on, which each call writes as `True` or `False`
or leaves at its default:

- one call that sets it is a bypass for that caller;
- calls of both values are two functions in one;
- no call that sets it leaves a branch that never runs.

It reads the same calls as `over-validation`, with the same exceptions. A flag that the function
only keeps or hands on is not reported. Tests are not read, so a flag that only tests set shows
as one that no call sets.

## pass-through-parameter

A parameter that functions hand on, one to the next, and none of them uses, until the last one.
Each of them must know of a value that only the last one needs: Ousterhout's pass-through
variable. It warns.

```text
warning[pass-through-parameter]: `jobs.report.report` takes `width` only to hand it on: 3 functions in a row pass it without a use, to `jobs.text.render`
  --> src/jobs/report.py:13:1
  = note: it is handed on at src/jobs/report.py:6:1, src/jobs/report.py:10:1, src/jobs/report.py:14:1
  = note: the path: `jobs.report.report` → `jobs.report.page` → `jobs.report.section` → `jobs.text.render`
```

- A chain counts when it reaches another module. The helpers of one module, which hand a value
  to each other, are its own: no other module's interface carries the value.
- A function hands a parameter on when its one use is an argument of one call of the project.
  A function that hands it to two calls or more works with it.
- A function's first parameter, after `self` or `cls`, is what it works on. To hand it to a helper
  is no pass-through.
- A forwarder adds nothing: a chain goes through it, and does not count it.
- A chain ends at a constructor, which hands values to the parts it makes. It ends at a function
  whose signature the chain does not choose, too: one that code hands around, or one that a
  method of the same name can stand in for.
- It reads the same calls as `over-validation`: those that ty resolves, outside tests.

## wide-class

A class whose `__init__` sets more than 15 attributes: three times what a reader holds in mind.
The notes say how to group them. A method that uses more than `held-in-mind` of the attributes
joins no group:

```text
error[wide-class]: `jobs.engine.Engine.__init__` sets 22 attributes: a reader cannot keep that many in mind
  --> src/jobs/engine.py:2:1
  = note: `retries`, `timeout`, `verbose`, `started`, `stopped` go together: `run` uses them and no other attribute
  = note: `cache`, `cache_hits`, `cache_misses` go together: `forget`, `lookup` use them and no other attribute
  = note: `queue`, `queue_limit`, `sent` go together: `push` uses them and no other attribute
  = note: `log`, `errors` go together: `note` uses them and no other attribute
  = note: `name`, `host`, `port`, `retries`, `timeout` and 3 more copy parameters of `__init__`: they can come as one settings object, such as a frozen dataclass
  = note: give each group of attributes that go together a class of its own
    │ def __init__(
```

It counts the attributes that `__init__`, and the methods that it calls, set on `self`. The
fields of a dataclass are not counted: a dataclass is a record. Nor is an attribute that only
`__init__` sets, to a function: a lambda, a method of the class, or a `cache`, `lru_cache` or
`partial` of a function. It is a method that keeps what it found.

## repeated-switch

The same switch in two functions or more: `isinstance` over subclasses of one class, or tests
of one enum's members or of the same strings. A new kind must be added to each switch. It warns,
because the switch can be the simpler design.

- A switch with a default is partial on purpose, and is not reported: a new kind gets the
  default, and needs no arm. The default is an `else`, a last `case _`, or, when each arm
  returns, raises, continues or breaks, the code after the switch. A default that raises is
  none: each kind needs an arm. A conditional expression always has a default.
- A switch is partial when one of its branches gives a default value and none raises. A
  default can give a wrong value to a new kind, as `cost` gives `0`: that is not seen.
- A test outside an `if`, a `match` or a conditional expression, as
  `any(isinstance(x, A) for x in xs)`, is a filter.

- A switch that ends in `assert_never` is exhaustive: a type checker finds each switch that a
  new kind misses. It is not reported. A `match` that names each member today is reported: no
  checker finds the member that it misses tomorrow.
- A switch over an enum tests half of its members or more (`repeated-switch.coverage`). A test of
  one or two members of many is a filter: a new member changes nothing in it.
- The switches must be apart. The methods of one class are one place, and so are the functions
  of the module that defines the kinds: a new kind is added next to them.
- Switches over strings go together when they share two strings and test the same attribute.
  `op.kind == "F"` and `job.mode == "F"` are other kinds. A switch on another value, such as a
  local variable, joins the attribute with which it shares the most strings. It does not join
  two attributes into one group.
- A test with `!=`, `is not`, `not in` or `not isinstance` is a guard: it holds each kind that
  it does not name, a new kind too. Tests that `and` or `or` join are one test, a filter.
- It reads `isinstance`, comparisons and `match` in functions, not in module code.
- A switch over classes that share no base class of the project is not reported.
- The history finds the kinds and the tests of a switch in each commit's lines by their names,
  without types: a test that writes a kind's name in an unusual way is missed. The commit in
  which the kinds first come counts as none. Test files are not read.

## copied-override

Sibling classes whose overrides of one method repeat three statements or more, at the start or
at the end. It warns.

- It compares statements as written: the same statements with other names do not count.
- It does not count what no Template Method takes in: a docstring, `pass`, an import, a `del`,
  and the call of the method that it overrides, `super().bind(...)`.
- It compares overrides in the direct subclasses of a class.

## parallel-hierarchy

Two classes whose subclasses come in pairs, one in each for each kind: `JsonReader` and
`JsonWriter`, `CsvReader` and `CsvWriter`. Each new kind then needs a class in each hierarchy.
It warns.

- A subclass's kind is its name, less the last word that most classes of its hierarchy end with:
  `Json`, less `Reader`. Classes of the same name in two hierarchies are a pair too.
- The classes below the two must share at least three kinds, and most kinds of each.
- Of two pairs of classes, one above the other, it reports the one that shares more kinds, or
  the lower one if they share the same.
- It reads only names. Pairs named in other ways are missed, and kinds that share a name by
  chance are not told apart.
- A pair whose classes' code names the other class does not count: a factory such as
  `from_config(config: plan.Snapshot)` bridges it already.

## wall-of-text

Text in the README, a comment or a docstring that a reader cannot scan. In the README, it warns of:

- a paragraph of more than 80 words or 6 sentences;
- a list with three items or more of 3 sentences or more;
- more than 200 words with no heading, short list item, table, code or picture between them;
- a table cell of more than 40 words or 2 sentences;
- a heading that lists four things or more.

In the code, it warns of a paragraph of a comment or a docstring of more than 120 words, once for
each class, function or module.

```text
warning[wall-of-text]: a paragraph of 148 words in 5 sentences in `jobs.retry.backoff`: readers skip a wall of text
  --> src/jobs/retry.py:19:1
```

- A paragraph is a run of lines between blank lines, at one indent.
- A run with a list item, a doctest, a field (`Args:`), a table, columns or a line under a
  heading is laid out to scan. It is no paragraph.
- The comments above a module's first statement are its header, such as a license. It does not
  read them.

What it misses:

- It reads one README: the first of `.github/README.md`, `README.md` and `docs/README.md`. It
  does not read other pages, or READMEs in other formats.
- It reads comments on their own lines, not those after code.
- It counts words and sentences. It does not read what they say.

The limits come from style guides (ASD-STE100, Google, Microsoft, digital.gov) and from the
READMEs of 26 well-known projects, whose paragraphs hold 79 words at most. A comment holds more
than a README's paragraph: at 120 words, 16 classes, functions and modules of CPython's standard
library hold a longer one.

## time-in-test

A test that waits for real time to pass, or reads the real clock. It is slow when it passes,
fails when the machine is busy, and checks something else on each run. It comes from
deslop-please.

```text
error[time-in-test]: `tests.test_clock.test_waits_for_the_worker` uses the real clock: `time.sleep`
  --> tests/test_clock.py:10:1
```

- The clocks are `time.sleep`, `asyncio.sleep`, `time.time`, `time.monotonic`,
  `time.perf_counter` (and their `_ns` forms), and `datetime`'s `now`, `utcnow` and `today`.
  ty says what a call calls, so an alias such as `from time import monotonic as now` counts.
- A test is the outermost function that holds the calls, with the classes around it, or its
  module. A function written in a test, and a decorator on it, are part of it.
- A wait of zero only yields, and is no use of the clock.
- A fake clock, `freezegun.freeze_time` or `time_machine.travel`, covers the test that it is in
  or on, and all of a module that it is in at the top.

## pass-through-layer

A module has at least two functions. Each returns a call to the same other module.
Each passes its parameters once, in order. The module can also contain imports and a docstring.
The check skips package initializers, decorators, default arguments, async functions and argument changes.
All functions need known callers. Keep a public facade when it protects clients from changes in the implementation.

## speculative-generality

A private function starts with an equality test against a string or integer and has an alternative branch.
At least two known calls pass the tested literal. An omitted argument, unpacking, or another value cancels the warning.
Check for callers outside the project before you remove the choice.

## redundant-model

A function copies at least three fields from one dataclass to another in the same module.
It must pass each field to the matching field of the constructor. The declarations must match, including types and defaults.
The check accepts plain dataclasses and frozen dataclasses. It skips methods, base classes, and extra decorators.
Keep separate models when they define different contracts.

## unnecessary-factory

A private module function returns one call to a project class.
It passes each parameter unchanged, in order, without defaults or keyword arguments.
The check skips callbacks, exported functions, and functions without known callers.
Keep a factory when it hides a construction decision or provides an extension point.

## duplicate-policy

Functions in different modules return the same Boolean expression over at least two parameters.
The expression must contain two comparisons and a number or string. Calls, attributes, and globals disqualify it.
The check compares parameters by position. The report uses `p0` for the first parameter and `p1` for the second.
Share one predicate only when both decisions must change together.

## redundant-conversion

A built-in `list` or `tuple` constructor consumes another list or tuple constructor.
The check also finds a constructor around a literal of the same type, or `list` around a list comprehension.
Keep the expression that gives the required result.

| Before | After |
| --- | --- |
| `list(["int", "float"])` | `["int", "float"]` |
| `tuple(tuple(decode(p) for p in parts))` | `tuple(decode(p) for p in parts)` |
| `tuple(list(items))` | `tuple(items)` |
| `list([item.id for item in items])` | `[item.id for item in items]` |

The check skips calls that discard the result. A bare call can keep an object alive.
It also skips custom constructors, argument unpacking, and conversions to mappings or sets.
Check identity before removing a copy. For example, `tuple(items)` can return the original tuple.

## unreachable-subsystem

This experimental check defaults to off. It needs a complete scan.
Use it for applications where the project contains all production callers.
A library with a command-line tool can have public callers that deslopy cannot see.

The check starts with script and plugin targets in project metadata, `__main__.py` and top-level `if __name__ == "__main__"` guards.
A launcher selects its package and subpackages. A standalone script selects other standalone modules.
Without a known entry point, the check stays silent.

The check follows production references between plain module functions and classes. A reference to a member reaches the whole class.
Module code, callbacks, package exports and references from excluded definitions keep their targets live.
The check also protects literal module and definition names. Computed names can hide uses.

It groups remaining definitions that reference each other, including cycles and paths across files.
Each group has at least two definitions and at least one public name.
The line count covers each definition once. A note identifies names that also occur in tests.

```text
main → current → shared
                  ↑
       old → helper
```

The report groups `old` and `helper`. The path from `main` keeps `shared` out of the group.

### Documented APIs

Signature checks and checks for unused code share explicit API declarations.
They read Markdown and reStructuredText in `doc/`, `docs/`, `README.md` and `README.rst` at the project root.

- In Markdown, use a mkdocstrings directive such as `::: shop.orders.Cart`.
- In reStructuredText, use top-level Sphinx directives such as `.. autoclass:: shop.orders.Cart`.
  The checks also recognize `autofunction`, `automethod`, `py:class`, `py:function`, `py:method` and `currentmodule`.

Use the name from the defining module. A class declaration protects its public methods.
A declaration for `shop.orders.Cart.total` protects that method and keeps the class and module out of whole-definition deletion reports.
Other methods remain eligible for individual findings.
Examples in code blocks and mentions in prose do not declare an API.

## test-only-function

This experimental check defaults to off. It needs a complete scan.
It reports a public module function when ty resolves a test call and finds no production reference.
The warning points to the definition and lists the test calls. Imports and name matches alone cannot trigger it.

```python
# report.py
def format_total(total):
    return f"Total {total}"

# tests/test_report.py
from report import format_total as render

def test_total():
    assert render(3) == "Total 3"
```

A production call or callback keeps `format_total` out of the report.
The check skips methods, decorated functions, package initializers and functions with nonliteral defaults.
It protects [documented APIs](#documented-apis), explicit imports, top-level wildcard imports, `__all__` exports, project entry points and names declared with `@hookspec`.
A literal name or a call on an unknown receiver can also hide a finding.

Check for external users and dynamic calls. If the function only helps tests, consider moving it into the test suite.

## test-only-method

This experimental check defaults to off. It needs a complete scan.
It reports a public instance method when ty resolves a test call and finds no production reference.
The report links the method to its test calls. A production reference to the bound method also counts as a use.

```python
# buffer.py
class Buffer:
    def __init__(self, data):
        self.data = data

    def snapshot(self):
        return tuple(self.data)

# tests/test_buffer.py
from buffer import Buffer

def test_contents():
    assert Buffer([1, 2]).snapshot() == (1, 2)
```

The check reports `Buffer.snapshot`. Check external callers before moving test logic out of the class.

The check skips decorated methods, inherited contracts, subclasses and classes with known subclasses.
It protects [documented APIs](#documented-apis) and classes exported through public packages or an explicit module `__all__`.
A package path with an underscore-prefixed component is private. Its imports alone do not establish a public API.

Passing a class to a registry can hide callers. Using it in a type annotation or `isinstance` check cannot.
The check also protects method names in unresolved attribute references and computed lookups on known classes.

## unused-public-method

This experimental check defaults to off. It needs a complete scan.
It looks for one public instance method with no known use.
Code outside the class must reference at least two other public instance methods.
The report points to the unused method and shows sites that use the other methods.

```python
class Graph:
    def __init__(self, edges):
        self.edges = edges

    def nodes(self): return self.edges.keys()
    def neighbors(self, node): return self.edges.get(node, ())
    def degree(self, node): return len(self.neighbors(node))

graph = Graph({"a": ["b"]})
for node in graph.nodes():
    print(graph.neighbors(node))
```

The check reports `Graph.degree`. Adding a reference to `graph.degree`, even as a callback, clears the warning.

The check skips [documented APIs](#documented-apis) and classes with bases, subclasses, decorators or explicit exports.
It protects protocol methods, decorated methods and names found in tests or unresolved attribute references.
A computed lookup on a known receiver protects each class in its type.
If several candidates remain, the check skips the class. External callers and dynamic dispatch can still escape detection.

## collapsible-abstraction

This experimental check defaults to off. It needs a complete scan.
It looks for two ways a single client can call the target directly.

- A client creates a temporary object and calls its only method once.
  The class has no state, bases or decorators. The method forwards the arguments in order.
  A private factory can sit between the client and the constructor.
- A private factory has the only reference to a private interface.
  The factory forwards its arguments to the only implementation. It has one client.

```text
Before   run → _make → Adapter.send → deliver
After    run → deliver
```

Check parameter names, external users and contracts before removing a layer.
Both checks produce ordinary diagnostics. Neither check generates edits.

## deletion-candidate

This experimental check defaults to off. It needs a complete scan.
It looks for private code with no known production use.

- A function or method has no known caller. The check skips callbacks and decorated definitions.
- A class has no reference from outside its body. Its methods can call each other.
- A module has no known import or reference from another module. The check skips package initializers.

A private helper joins the group when all its known callers belong to that group.
A common helper can serve two branches of the group and still count once.
A caller outside the group keeps the helper out. The check skips recursive function groups.

The check limits class and method reports to classes without decorators, bases or metaclass arguments.
It skips methods on base classes, protocol methods, stubs and methods with variable argument lists.
A computed attribute lookup on a known instance can hide calls to any method on its class.
The check skips these classes and their methods.

Whole classes can contain plain methods, docstrings and `pass`. Whole modules can also contain imports and plain classes.
The estimate counts each definition once. A whole module report counts every file line, including comments and imports.

The check uses imports, strings, project entry points and [documented APIs](#documented-apis) to protect possible users.
A resolved import can keep an otherwise uncalled function out of the report.
A note identifies names that also occur in tests. Unrelated code can use the same name.
Check dynamic imports, plugin registration, import side effects and external users before you delete code.

If `compat-shim` flags the same definition in the same file, deslopy reports the higher severity.
At equal severity it reports `compat-shim`. This affects lint reports and baselines.

## forwarding-chain

This experimental check defaults to off. It needs a complete scan and considers only private module functions.
At least two functions must each return one call that passes every parameter in order.
The check excludes defaults, variadic parameters, keyword arguments and asynchronous wrappers.
It stops at a shared target and leaves unused groups to `deletion-candidate`.

```text
Before   service.run → service._start → middle._adapt → middle.finish
After    service.run → middle.finish
```

Check keyword names and module dependencies before changing callers. Keep a layer that isolates an external API.

## Experimental simplifications

These checks default to off. Enable each check separately.

```toml
[tool.deslopy.lints]
constant-argument = "warn"
unused-parameter = "warn"
single-use-abstraction = "warn"
dead-branch = "warn"
temporary-list = "warn"
```

The first four checks require a complete scan and at least one known call.
They skip explicit exports, callbacks, decorated functions, variadic signatures and calls with unpacked arguments.
They also skip names that occur in tests. An unrelated name in a test can hide a finding.
Check external clients before you change a signature. Clients can import a function without an explicit export.

### constant-argument

At least two known calls supply the same string, integer or boolean. An omitted argument stops the check.
For example, if every call passes `scale=10`, consider putting the constant in the function.
A more specific `dead-branch` or `speculative-generality` finding takes precedence.

### unused-parameter

A function never mentions a parameter, or initial assignments overwrite it before its first read.
The check skips `self`, `cls`, names that start with `_`, and functions that inspect local variables.
Check for side effects before you delete an argument such as `record_visit()`.

### single-use-abstraction

A private module function takes one required argument and returns one simple expression that uses it once.
Only one call in the same file uses the function. Consider inlining `def _units(order): return int(order.quantity)`.
Keep the helper if its name explains a decision or the type annotation protects a boundary.

### dead-branch

At least two known calls supply the same boolean. The function tests the parameter directly in an `if` or conditional expression.
The test can include `not`. The check skips reassigned parameters. It does not infer conditions from comparisons.
For example, if all calls pass `verbose=False`, check whether you can remove the body of `if verbose:`.

### temporary-list

The check finds `tuple([f(x) for x in xs])`. It skips asynchronous comprehensions.
A generator can save memory for large inputs. The list can be faster, especially for small inputs.
Measure the effect before changing the code. A generator can also change how Python handles `StopIteration`.

## repeated-operation

Two client modules call the same two methods on one receiver. This experimental rule is off by default.

- The calls must be adjacent statements, or one call must occur inside the other.
- Both methods must resolve to one class. Both client modules must differ from the class's module.
- Operators, constants, and argument positions must match. Function parameters can have different names.
- It skips local aliases, conditional arguments, and intermediate assignments. It reports one group per ordered method pair.

For example, two clients each read stock, subtract one, and write the count back.
A single `Catalog.reserve(name)` method can own that change.

## data-clump

Three or more parameters follow the same calls until one function uses them. This experimental rule is off by default.

- The group must travel unchanged through at least two resolved calls and cross a module boundary.
- It follows positional and keyword arguments, including renamed parameters. It reports the start of the group.
- Unpacked arguments, ambiguous calls, and a value used by an intermediate function break the chain.
- A finding shows which values travel together. Check whether one object can name them without changing a public interface.

## unused-return-value

Every known call to a private function discards its result. This experimental rule requires a complete scan and defaults to off.

- The function name starts with an underscore. It must return a known non-None value on every returning path.
- A single call that uses the result excludes the function. A callback reference, export, or test use also excludes it.
- It skips decorated functions, generators, coroutines, special methods, and methods with an unresolved caller or override.
- A private name in a string can indicate reflection. The rule skips matching names throughout the project.
- Check whether a caller missed the value. Preserve side effects when removing a return expression.

## Experimental design checks

These checks default to off. Each runs through the normal linter.
Start with one check and compare the suggested change with the original code.
A shared operation can reduce the places that need a fix, even when it adds lines.

```toml
[tool.deslopy.lints]
empty-context-manager = "warn"
repeated-cleanup = "warn"
repeated-error-translation = "warn"
unpacked-object = "warn"
feature-envy = "warn"
callable-class = "warn"
repeated-default = "warn"
scattered-invariant = "warn"
exclusive-fields = "warn"
repeated-transaction = "warn"
repeated-construction = "warn"
manual-dispatch = "warn"
change-coupling = "warn"
```

[Package results and refactoring trials](pattern-trials.md#design-checks-and-their-inverses)

## empty-context-manager

A private module function uses the standard `@contextmanager` or `@asynccontextmanager` decorator.
It has one required parameter. After an optional docstring, it only yields that parameter.
The check skips decorators from other libraries, explicit `__all__` exports and functions with setup or cleanup.
Consider `contextlib.nullcontext` if callers only need a context manager.
Keep the wrapper if callers also rely on its decorator behavior.

## repeated-cleanup

Two methods of one class guard the same field, call the same method and clear the field.

```python
if self.timer is not None:
    self.timer.cancel()
    self.timer = None
```

The call must take no arguments. The field must belong to the original receiver.
The check skips a reassigned receiver and guards with an `else`.
Keep any later statements under the original condition. They can depend on whether cleanup ran.

## repeated-error-translation

Two functions in the same file catch the same exception and raise the same replacement.
Each handler must contain only a raise with the caught exception as its explicit cause.
The check compares the written names and the replacement expression.
The replacement must call a class directly. A factory can already hold the shared logic.
The check skips retries, multiple handlers and translations that depend on other local values.

For example, HTTPX translates `zlib.error` into `DecodingError` in several decoders.
Share a translation only if the callers need the same message, cause and recovery behavior.

## unpacked-object

At least two calls pass three or more distinct fields of one object to the same function or constructor.
Every known production call must pass those fields in the same positions or keyword arguments.
Each corresponding parameter must be required. The calls can appear in one function.

The target module must define or already reference the type that owns the fields.
The check skips copies of the same type, exported interfaces, callbacks and calls that unpack arguments.
It needs a complete scan and a known signature.

For example, every call to `connect` passes `config.host`, `config.port` and `config.tls`.
Consider passing `config` directly.
If other clients need the existing signature, put the call in one method on the class.
See the [attrs trial](pattern-trials.md#attrs-argument-trial).

## feature-envy

An instance method ignores its receiver and reads at least three distinct fields from its only other parameter.
The parameter must name one instance type. The check skips protocols, unions and reassigned parameters.
The fields must resolve to one other project class. A write or an unresolved direct attribute excludes the method.
The check skips decorated methods, special methods and classes with bases, decorators or metaclass arguments.
Consider moving the operation if the other class owns the decision. A separate formatter can be intentional.

## callable-class

A private class has one instance method that ignores its receiver. The method can be `__call__`.
All known production references construct the class with no arguments and immediately call that operation.
For example, `_Trim().apply(text)` can become `_trim(text)`.

The check needs a complete scan. It skips explicit exports, stored instances, inheritance, decorators and additional class state.
Keep the class if external code relies on its identity or registers it dynamically.

## repeated-default

At least three functions use the same literal when the same project field is `None`.
The check accepts both orders of a conditional expression, such as `page.title if page.title is not None else "untitled"`.
A truth test can change the result for an empty string. The check skips truth tests.
Share the fallback in an accessor when it belongs to the field.

## scattered-invariant

Functions in separate modules reject the same value of a resolved field.
Each guard compares the field with a number or string and raises the same built-in exception type.
For example, `config.size < 2` and `self.config.size < 2` can refer to the same field.
The messages can differ. The check skips compound tests and fallback branches.
The guard must appear directly in the function body. A nested guard can depend on a caller-specific condition.
The diagnostic lists direct assignments when it can resolve them. Check for other mutations and external writers.
Move the rule to the type only if every valid instance must satisfy it.

## exclusive-fields

A constructor rejects both missing and both present arguments with a guard such as
`if (value is None) == (error is None): raise ValueError()`.
It stores each optional parameter in a field of the same name. A second method reads both fields.
Consider separate success and failure variants if this makes the remaining checks unnecessary.

## repeated-transaction

Two functions perform work in a `try` block and commit at the end.
Their single handler catches the same built-in exception, rolls back the same local object and raises again.
The objects must resolve to the same project class. Both calls take no arguments.
The check skips `else`, `finally`, extra recovery steps and exception groups.
A shared context manager can preserve the order and boundaries of these operations.

## repeated-construction

Two functions build the same nested graph of project objects.
The check resolves the constructors and compares the expressions with parameters named by position.
For example, `Client(Address(host, 443))` and `Client(Address(server, 443))` can match.
It skips computed arguments, unpacking and unknown constructors. Consider a named constructor for a recurring configuration.

## manual-dispatch

Two functions map the same string keys to the same project functions.
Each switch must call at least two different functions. Each branch returns a call with the same positional names.
The check accepts consecutive returns under `if`, an `if` chain or a `match`.
It skips default products, guarded cases and keyword arguments.
Keep the original behavior for an unknown key when sharing a dispatch table.

## change-coupling

Two top-level functions in different modules have a resolved reference between them.
Git names both functions in at least three commits within the configured `history.months` period.
The shared commits must account for at least 75% of the counted commits for each function.

- The check uses the function names in Git diff hunk headers. It counts each function once per commit.
- It skips merges and changes to more than five Python files in the history scan.
- It needs a complete scan and available [history](#history). It follows file renames.
- Git can omit a function name or name a nearby function. Renaming a function can lose earlier matches.
- The general history note counts files. The diagnostic counts named functions, so these totals can differ.

The warning points to the current reference. Inspect the shared changes before moving code.

## repeated-traversal

Two methods of one class repeat the same tree walk. This experimental check defaults to off.

- Each method starts a list or a standard-library deque with its receiver.
- The loop takes one node, sets attributes on it, then extends the queue with that node's children.
- The container, pop method, and child attribute or method must agree. Local variable names can differ.
- Pruning, early exits, queue access during the visit, and recursive walks fall outside the check.

An iterator can yield the node before reading its children. This keeps the original order when a visit changes children.

## repeated-adapter

Two functions use the same built-in `hasattr` probe and return the same pair of method calls.
This experimental check defaults to off.

- Both calls must use the tested receiver. It must resolve to an imported module or a project class.
- The check compares both complete branches, including the argument expressions.
- It also compares an enclosing `try` when the probe is its only body statement.
  For this form, both sites must share a source file.
- It reads branches at function level. Different local names and different ways of writing a fallback can hide a match.

Share the translation in a function, or reuse an existing method with that behavior.

## repeated-backend

Two functions in one file choose the same backend modules for different operations. This experimental check defaults to off.

- Both functions test the same selector name against the same project constants.
- Each constant selects the same module in both functions. At least two modules must participate.
- Every branch returns a direct call to a project function on that module.
- Each switch calls one operation, such as `encode`. Another switch must call a different operation, such as `decode`.

Consider a shared function that selects the module. Keep any differences in arguments and errors.
See the [dnspython example](pattern-trials.md#strategy).

## constructor-family

Two functions use the same setting to choose different product roles. This experimental check defaults to off.

- The selector must resolve to the same project field or module variable, with the same expression at both sites.
- Each switch must test the same two or more enum members or strings.
  Both selection checks accept `if`/`elif`, consecutive `if` statements with early returns, and `match`.
- Each arm must return a direct call to a project class. Its name must match the kind and role, such as `CsvReader`.
- A default may raise. A `case` guard, a default product, or a separate parameter in each function excludes the candidate.

Choose the reader and writer together in one table. Each caller can still supply its own constructor arguments.

[Package trials and example refactors](pattern-trials.md)

## dataclass-copy

A function builds a frozen dataclass, then immediately returns another instance of the same class.
Both calls supply every field. At least two fields repeat simple names or literals.
One field changes using the first instance. Consider `dataclasses.replace` for that field.

The check reads plain dataclasses defined in the same module. It skips inheritance, custom initialization, and field factories.
This experimental check defaults to off.

## repeated-state-scope

Two methods of one class save state, change it inside a `try`, and restore it in `finally`.
The check follows a receiver attribute or paired method calls on the same receiver.
It compares the arguments used to restore the saved state. It skips exception handlers and extra cleanup steps.
A shared context manager can own setup and restoration. This experimental check defaults to off.

## repeated-property

At least three properties in one class read and write matching string keys on the same backing attribute.
The getter and setter must agree on the field type. The group must share that type.
Each getter and setter contains one operation after its docstring.
Consider a descriptor when it reduces code and retains public types and documentation. This experimental check defaults to off.

## repeated-handler-chain

Two functions try the same project functions in order. Each handler receives the same positional parameter slots across callers.
Each caller returns the first result other than `None`. An exhausted chain returns `None`.
A caller can assign the result separately or use `if (result := lookup(key)) is not None:`.
The check skips truth tests, alternate fallbacks, extra operations, and exception handling.
A single dispatch function can preserve the order and stop condition. This experimental check defaults to off.

## Experimental README checks

These checks use the same Markdown reader as `wall-of-text`. They run only on the whole project.
Each check defaults to off. To try them, add these entries to `pyproject.toml`.

```toml
[tool.deslopy.lints]
empty-claim = "warn"
repeated-pitch = "warn"
section-bloat = "warn"
buried-quickstart = "warn"
badge-soup = "warn"
```

### empty-claim

Look for “blazing fast”, “blazingly fast”, “lightning fast”, “production ready” and “seamless integration”.
Hyphens and spaces match alike. A link in the block or a number in the sentence suppresses the finding.
The check skips block quotes, code, and common negations. It cannot assess the quality of the evidence.

### repeated-pitch

A sentence from the first 100 words of prose appears under another heading.
The check compares sentences of at least 12 words and ignores case and whitespace.
It skips sentences with inline code. It does not detect paraphrases.

### section-bloat

Five consecutive headings at the same level have at most one short paragraph each.
A short paragraph has at most 15 words. Questions, links, lists, examples and tables interrupt the run.
Consider a single list when each heading introduces one fact.

### buried-quickstart

More than 250 words of paragraphs and list items precede the first example.
The check recognizes shell and Python code blocks and common commands such as `pip install` and `uvx`.
It skips documents without a recognized example. It does not run commands.

### badge-soup

More than six badges appear together, with at most two intervening lines between adjacent badges.
The check recognizes common badge URLs in Markdown images and HTML image tags. It skips Markdown tables.
