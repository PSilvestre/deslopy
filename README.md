<p align="center"><img src="https://raw.githubusercontent.com/PSilvestre/deslopy/main/docs/logo.svg" alt="deslopy" width="400"></p>

deslopy finds the structure in a Python project that makes the code hard to change: modules
that use each other in a circle, classes whose insides the callers work on, packages that show
more than they hide. Line linters such as ruff and type checkers do not see these problems:
each line is fine, and the design is not.

<p align="center"><img src="https://raw.githubusercontent.com/PSilvestre/deslopy/main/docs/terminal.webp" alt="deslopy reports a module cycle, a tangle, a field leak, a shallow module and a needless None check" width="1232"><br><sub>Run <code>make demo</code> to record the <a href="https://github.com/PSilvestre/deslopy/tree/main/docs/demo/project">shop project</a>.</sub></p>

The rules are those of [A Philosophy of Software Design](https://web.stanford.edu/~ouster/cgi-bin/book.php)
(Ousterhout): deep modules and narrow interfaces. deslopy brings the rules of
[deslop-please](https://github.com/deterministic-machines/deslop-please) to Python. It is one
binary, with the type inference of [ty](https://github.com/astral-sh/ty) built in. It does not
import or run your code.

Coding agents often write code with these problems: each line passes the linters, and the design
gets worse. So each finding says what to fix, in words that an agent can act on.

## Install

```sh
uv tool install deslopy     # or: pipx install deslopy, pip install deslopy
uvx deslopy                 # run it once, install nothing
```

## Usage

```text
deslopy [PACKAGE.MODULE] [--allow FILE] [--baseline FILE] [--update-baseline FILE]
        [--json | --sarif] [--full] [--python PATH]
```

```text
$ deslopy
error[field-leak]: `Cart.items` is known outside `Cart`: 2 places in 1 module
  --> src/orders/checkout.py:16:1
  = note: src/orders/checkout.py:16:1: `orders.checkout.pay`
  = note: src/orders/checkout.py:21:1: `orders.checkout.pay`
    orders.cart.Cart
      items ◀━━━ 2  orders.checkout
      kept: _discount
  ...
deslopy: 7 errors, 2 warnings, well done!
```

- The project is the nearest directory upward with a `pyproject.toml`.
- `PACKAGE.MODULE` limits the report to what concerns one package or module.
- The text report groups fields of the same class by lint, then by client module.
  Each field lists its access count and caller locations. JSON, SARIF, and baselines identify each field separately.
- The report shows the five highest-ranked reports. A group takes the rank of its first finding.
  Errors come first, then findings by [lint](#lints), recent changes, and size.
  `--full` shows all reports and every field access location.
- It reads the git history by default. `history = false` in `[tool.deslopy]` turns it off. A
  shallow clone reads none, unless `history = true`.
- The exit status is 0 for a complete scan without errors. Warnings do not count.
  Errors and incomplete scans return 1. If deslopy cannot run or write a baseline, it returns 2.
- deslopy reads the Python environment as ty does: `VIRTUAL_ENV`, an active Conda environment,
  `.venv`, or `python3`. Install the project's dependencies first.
  For conditional dependencies, deslopy checks the Python minor version, host platform and architecture.
  It treats unknown conditions, such as a Python patch version, as possible requirements.
- `--python PATH`, or `python` in `[tool.deslopy.environment]`, names another environment.

## Review module coupling

Run `deslopy --coupling` to find Python modules that depend on each other and often change together.

```bash
deslopy orders --coupling --days 7
deslopy --coupling --full
deslopy --coupling --co-reads pairs.json --json
```

The report shows each file's edit count, the joint changes and one resolved reference.
Use `--json` for all pairs and their joint Git commit IDs.
Inspect the changes to see if two modules implement the same decision.

The review needs Git history. It runs separately from lint checks and leaves baselines unchanged.
See [module coupling](docs/lints.md#module-coupling) for ranking, limits and optional session counts.

## Project invariants

Add `invariants.toml` at the project root or in a package. Run `deslopy` as usual.
Without a declaration file, the invariant checks stay silent.

```toml
[TL-1]
statement = "Accepted slots have positive duration and never overlap."
protects = ["timeline.Timeline._slots"]
writers = ["timeline.Timeline.__init__", "timeline.Timeline.book"]
dependents = ["timeline.Timeline.busy"]
tests = ["test_timeline.py::TestTimeline::test_bookings"]
simplification = "Busy time is the sum of durations. Queries need no interval merge."
```

Deslopy flags a caller that appends a slot directly. The test checks that booking rejects overlaps.
Deslopy never runs the test or assumes the statement is true.

See the [file format and limits](https://github.com/PSilvestre/deslopy/blob/main/docs/lints.md#project-invariants)
and the [invariants skill with two examples](https://github.com/PSilvestre/deslopy/tree/main/skills/invariants).

Every binary includes the matching skill, examples and editor schema. Installation is optional and works offline.

```sh
deslopy --install-skill ~/.codex/skills
deslopy --install-skill ~/.claude/skills
```

Each command creates an `invariants` directory. It refuses to overwrite existing skills, including shared links.
To review an upgrade, install into an empty directory first.

Start with `scattered-invariant = "warn"` under `[tool.deslopy.lints]` to locate repeated guards and direct assignments.
[Experimental checks](https://github.com/PSilvestre/deslopy/blob/main/docs/lints.md#experimental-invariant-checks) can then flag repeated work and changes to permissions.

## Simplification experiments

Enable the [experimental project checks](docs/lints.md#unreachable-subsystem) in `pyproject.toml`.

```toml
[tool.deslopy.lints]
unreachable-subsystem = "warn"
test-only-function = "warn"
test-only-method = "warn"
unused-public-method = "warn"
collapsible-abstraction = "warn"
deletion-candidate = "warn"
forwarding-chain = "warn"
```

Run `deslopy --full` to review the groups and callers. Set a rule to `"error"` to fail the check.
Use `unreachable-subsystem` only in applications where you know the entry points.
Check external callers before changing public APIs.
See [`test-only-function`](docs/lints.md#test-only-function), [`test-only-method`](docs/lints.md#test-only-method) and [`unused-public-method`](docs/lints.md#unused-public-method) for examples.

## Adoption

On an existing project, record the current findings once as a baseline. Then fail only on new
ones:

```sh
deslopy --update-baseline .deslopy.baseline   # write the baseline, then commit it
deslopy --baseline .deslopy.baseline          # fails on new findings only
```

Two lists pass findings. Each holds one `<lint> <key>` per line, with `#` comments.

- The baseline holds known debt. It only shrinks: an entry whose finding is gone fails the
  check until you remove its line, or run `--update-baseline` again. A check of one package
  sees only its own findings, so it names no entry fixed.
- An incomplete scan still reports findings. JSON sets `complete` and `ok` to false. SARIF marks the invocation unsuccessful.
  The scan cannot mark entries fixed or write a baseline.
  Check the reported files and install missing dependencies before you update the baseline.
- The allow file holds exceptions: findings where deslopy is wrong for the code. Each entry needs
  a reason, a comment above its block, which holds until the next blank line. No command writes
  it. `--update-baseline` leaves out what `--allow` passes. Add `--allow .deslopy.allow` to
  each command when you have one.
- From 0.3, rename `.deslopy.allow` to `.deslopy.baseline`: it holds debt, not exceptions.
- The summary counts the new findings, those in the baseline, and those allowed.
- A smaller circle than a listed one is not new. A listed warning is not shown.

Set a lint to `error`, `warn` or `off` in `pyproject.toml`. An error fails the check, and a
warning does not. The same file sets the limits that the lints count against:
[docs/lints.md](https://github.com/PSilvestre/deslopy/blob/main/docs/lints.md#limits) lists them.

```toml
[tool.deslopy.lints]
lone-interface = "error"
comment-noise = "off"

[tool.deslopy.limits]
held-in-mind = 7        # what a reader holds in mind; 5 by default
long-file.lines = 3000
```

[pre-commit](https://pre-commit.com) or [prek](https://github.com/j178/prek):

```yaml
# Builds deslopy from source, which needs Rust.
- repo: https://github.com/PSilvestre/deslopy
  rev: v0.8.0
  hooks:
    - id: deslopy
      args: [--baseline, .deslopy.baseline]
# Or the wheel from PyPI.
- repo: local
  hooks:
    - id: deslopy
      name: deslopy
      entry: deslopy --baseline .deslopy.baseline
      language: python
      additional_dependencies: [deslopy]
      pass_filenames: false
      types: [python]
```

GitHub Actions:

```yaml
- uses: actions/checkout@v7
  with:
    fetch-depth: 0   # the history ranks the findings
- uses: astral-sh/setup-uv@v7
- run: uv sync && uvx deslopy --baseline .deslopy.baseline
```

Coding agents, in `AGENTS.md`:

```markdown
- Run `deslopy` to check the code structure. Fix its findings from first principles; do not move
  code only to hide them.
    - `module-cycle`, `tangle`: which layer is each module on?
    - `field-leak`, `shallow-module`: why do these attributes or functions exist? Can a narrow
      interface hide them? Fix the pattern, not each finding.
- Do not check what a type says. If a value can be invalid, validate it once at the boundary,
  and give it a type that says so.
```

## Lints

| Lint | Finds | Default |
| --- | --- | --- |
| `invariant-write` | Code outside the declared writers changes a protected field. | error |
| `invariant-read` | Code outside the declared readers reads a protected field. | error |
| `invariant-escape` | A method returns a protected mutable container directly. | warn |
| `immutable-field` | Code changes a protected field outside initialization. | error |
| `invariant-construction` | Code constructs a protected type outside its declared factories. | error |
| `forbidden-call` | Code calls a forbidden operation within the declared boundary. | error |
| `stale-invariant` | An invariant names a missing, ambiguous or unsuitable symbol. | error |
| `duplicate-invariant` | Two files declare the same invariant ID. | error |
| `unchecked-invariant` | An invariant has no test or names a missing test. | warn |
| `unknown-invariant` | A reliance comment names an unknown invariant. | error |
| `redundant-sort` | A consumer sorts a field declared sorted. | off |
| `redundant-dedup` | A consumer counts distinct values in a field declared unique. | off |
| `redundant-guard` | A consumer checks a declared field guarantee again. | off |
| `redundant-copy` | A consumer copies a field declared immutable. | off |
| `redundant-normalization` | A consumer normalizes a field already in the declared form. | off |
| `unused-permission` | A permitted operation has no resolved use. | off |
| `stale-dependent` | A dependent has no resolved path to the guarantee. | off |
| `invariant-bypass` | A local alias can bypass field ownership. | off |
| `unprotected-construction` | A direct allocation bypasses a protected factory. | off |
| `invariant-weakening` | A change relaxes an invariant. | off |
| `module-cycle` | Sibling modules that use each other in a circle. | error |
| `tangle` | Things that know each other in a circle, across modules or more than 5 of them. | error |
| `field-leak` | Code outside a class that works on an attribute the class guards. | error |
| `navigation` | Code outside a class that reaches through an attribute it guards to the part's own members. | warn |
| `shallow-module` | A package that shows more than 5 functions and hides no more than it shows. | error |
| `wide-directory` | A directory of more than 15 Python files and directories. | error |
| `long-file` | A file of more than 2,000 lines. | error |
| `compat-shim` | An explicit deprecation marker or warning. | error |
| `compat-comment` | A compatibility note on a declaration. | off |
| `over-validation` | A check for a `None`, an attribute or an import that the project always has, or one whose answer the types give. | error |
| `comment-noise` | A label that no source defines, decision history, or a comment that names the line under it. | error |
| `lone-interface` | An abstract class or a `Protocol` that one class of the project implements. | warn |
| `temporal-interface` | A class whose callers must call its methods in an order. | error |
| `literal-flag` | A boolean parameter that each call writes as a literal. | error |
| `pass-through-parameter` | A parameter that 3 functions in a row hand on, and none of them uses. | warn |
| `wide-class` | An `__init__` that sets more than 15 attributes. | error |
| `repeated-switch` | The same switch over kinds, in two functions or more. | warn |
| `copied-override` | Sibling overrides that repeat three statements or more. | warn |
| `parallel-hierarchy` | Two classes whose subclasses come in pairs, one in each for each kind. | warn |
| `wall-of-text` | Text in the README, a comment or a docstring that a reader cannot scan. | warn |
| `time-in-test` | A test that sleeps, or reads the real clock. | error |
| `pass-through-layer` | A module only forwards calls to another module. | warn |
| `speculative-generality` | Every known call selects one branch of a private function. | warn |
| `redundant-model` | A converter copies every field between matching dataclasses. | warn |
| `unnecessary-factory` | A private function passes its arguments directly to one constructor. | warn |
| `duplicate-policy` | Functions in separate modules repeat the same decision. | warn |
| `redundant-conversion` | A list or tuple constructor repeats a conversion. | warn |
| `unreachable-subsystem` | No known application entry point reaches a group of related definitions. | off |
| `test-only-function` | Only tests call a public function in this project. | off |
| `test-only-method` | Only tests call a public instance method in this project. | off |
| `unused-public-method` | A public method has no known use on a class with active clients. | off |
| `collapsible-abstraction` | One client can bypass a forwarding class or a factory and its private interface. | off |
| `deletion-candidate` | A private function, method, class or module has no known production use. | off |
| `forwarding-chain` | At least two private functions pass the same arguments to the next layer. | off |
| `constant-argument` | At least two calls pass the same literal to a parameter. | off |
| `unused-parameter` | A function never reads the value that a caller supplies. | off |
| `single-use-abstraction` | A private helper wraps one expression for one call in its module. | off |
| `dead-branch` | All known calls pass the same boolean to a condition. | off |
| `temporary-list` | A tuple consumes a list comprehension. | off |
| `repeated-operation` | Two client modules repeat the same pair of method calls on one object. | off |
| `data-clump` | Three or more parameters travel together through two calls across modules. | off |
| `unused-return-value` | Every known caller discards a private function's result. | off |
| `empty-context-manager` | A private context manager only yields its input. | off |
| `repeated-cleanup` | Methods repeat the same resource cleanup and reset. | off |
| `repeated-error-translation` | Several handlers translate the same exception in the same way. | off |
| `unpacked-object` | Several calls pass the same fields of one object. | off |
| `feature-envy` | An instance method ignores its receiver and works on another class. | off |
| `callable-class` | Clients construct a stateless class only to call its one operation. | off |
| `repeated-default` | Functions repeat the same fallback for a missing field. | off |
| `scattered-invariant` | Several modules reject the same value of a field. | off |
| `exclusive-fields` | An initializer requires exactly one of two optional fields. | off |
| `repeated-transaction` | Functions repeat the same commit and rollback protocol. | off |
| `repeated-construction` | Functions repeat a nested constructor call. | off |
| `manual-dispatch` | Several functions map the same keys to the same operations. | off |
| `change-coupling` | Related functions in separate modules repeatedly change together. | off |
| `repeated-traversal` | Methods repeat the same tree walk to update node attributes. | off |
| `repeated-adapter` | Functions repeat a capability check, its fallback, and its error handling. | off |
| `repeated-backend` | Functions choose the same modules for different operations. | off |
| `constructor-family` | Separate switches use one setting to select matching product families. | off |
| `dataclass-copy` | A second frozen dataclass constructor changes one field of a local instance. | off |
| `repeated-state-scope` | Methods save, change, and restore the same state. | off |
| `repeated-property` | Three typed properties read and write their own keys in one mapping. | off |
| `repeated-handler-chain` | Functions call the same handlers in order until one returns a result. | off |
| `empty-claim` | A promotional phrase in the README lacks a measurement or link. | off |
| `repeated-pitch` | Another README section repeats a sentence from the introduction. | off |
| `section-bloat` | Five consecutive short sections could form a list. | off |
| `buried-quickstart` | More than 250 words precede the first command or example. | off |
| `badge-soup` | The README groups more than six badges together. | off |

The `repeated-operation` key includes the calls with parameter names replaced by positions.
If you enabled this check before 0.6.2, review the new keys and update its baseline and allow entries.

The checks marked `off` are experimental. Enable each under `[tool.deslopy.lints]` with `"warn"` or `"error"`.

[docs/lints.md](https://github.com/PSilvestre/deslopy/blob/main/docs/lints.md) says what each lint finds and what it misses. The pictures below
show four findings in the [demo project](https://github.com/PSilvestre/deslopy/tree/main/docs/demo/project), and one way to fix each.

![module-cycle: pricing.total asks discounts.value for the coupon, and discounts imports pricing back for gross; after, pricing hands discounts the gross amount, and discounts imports nothing](https://raw.githubusercontent.com/PSilvestre/deslopy/main/docs/module-cycle.svg)

![tangle: Warehouse.dispatch makes a Courier with itself, and the Courier reads the warehouse address back; after, the Warehouse gives the Courier its address, and the Courier no longer knows the Warehouse](https://raw.githubusercontent.com/PSilvestre/deslopy/main/docs/tangle.svg)

![field-leak: pay checks and clears cart.items itself; after, it asks the cart whether it is empty, and tells it to clear, and only Cart works on its list](https://raw.githubusercontent.com/PSilvestre/deslopy/main/docs/field-leak.svg)

![shallow-module: buy calls has, stock, set_stock and price of Catalog to take one item; after, Catalog has reserve, which does those steps, and shows three methods](https://raw.githubusercontent.com/PSilvestre/deslopy/main/docs/shallow-module.svg)

The lints that read the code show the line they are about:

```text
error[over-validation]: `orders.checkout.pay` lets `coupon` be None, but its 2 calls never pass None
  --> src/orders/checkout.py:15:1
  = note: its calls are at src/orders/app.py:18:1, src/orders/app.py:19:1
  = note: take None out of its type, and remove the checks for None
    │ def pay(cart: Cart, gateway: Gateway, coupon: str | None = None, *, dry_run: bool = False) -> int:
```

## Design patterns

These lints suggest design patterns when the code shows repeated work.
The [experimental design checks](docs/lints.md#experimental-design-checks) also look for unnecessary classes, scattered rules and functions that change together.
All checks in that group default to off.

| Lint | The code shows | The pattern |
| --- | --- | --- |
| `repeated-switch` | `isinstance` over subclasses of one class, in several functions | A method on the base class when the kinds grow; `assert_never` at the end of each switch when the switches grow |
| `repeated-switch` | Tests of an enum's members or of strings, in several functions | State or Strategy when the kinds grow; an enum and `assert_never` when the switches grow |
| `copied-override` | Sibling overrides that repeat the same steps | Template Method |
| `parallel-hierarchy` | Subclasses in pairs: `JsonReader` and `JsonWriter` | Bridge, or one class for each pair |
| `wide-class` | Many attributes that `__init__` copies from its parameters | A settings object, such as a frozen dataclass |
| `empty-context-manager` | A generator only yields its input | `contextlib.nullcontext` |
| `repeated-cleanup` | Methods repeat a guard, cleanup and reset | Extract Function |
| `repeated-error-translation` | Handlers translate the same error | Shared exception translation |
| `unpacked-object` | Calls repeat the same fields of one object | Preserve Whole Object |
| `feature-envy` | A method works on another class's fields | Move Function |
| `callable-class` | Callers immediately use one stateless operation | First-class function |
| `repeated-default` | Several functions supply one fallback | Shared accessor or Special Case |
| `scattered-invariant` | Modules enforce the same constraint | Validation on the owning type |
| `exclusive-fields` | A constructor accepts exactly one of two fields | Separate variants |
| `repeated-transaction` | Callers commit and roll back in the same way | Unit of Work or context manager |
| `repeated-construction` | Callers build the same nested objects | Named constructor |
| `manual-dispatch` | Switches repeat one mapping from keys to functions | Dispatch table |
| `repeated-traversal` | Separate methods repeat the queue and child lookup | Iterator |
| `repeated-adapter` | Several callers translate the same API difference | Adapter |
| `repeated-backend` | Several operations repeat the same choice of module | Strategy, with a module for each backend |
| `constructor-family` | Several switches pair constructors by backend | Abstract Factory, often a table of callables |
| `dataclass-copy` | A second constructor changes one field | `dataclasses.replace` |
| `repeated-state-scope` | Methods save and restore the same state | Context manager |
| `repeated-property` | Typed accessors share one storage rule | Descriptor |
| `repeated-handler-chain` | Several callers repeat an ordered search | Chain of Responsibility |

The git history tells which grows, and which code changes together:

```text
$ deslopy --full
warning[repeated-switch]: 2 functions switch on the members of `orders.delivery.Delivery`: a new kind must be added to each
  --> src/orders/pricing.py:18:1
  = note: the history: 2 commits of the last 12 months changed its code, 2 of them in 2 or more of its 2 modules
  = note: the others are at src/orders/shipping/__init__.py:13:1
  = note: the history: 1 commit added a kind, and 0 commits added switch code for the kinds there were: the kinds grow faster
  ...
warning[parallel-hierarchy]: The subclasses of `orders.receipts.Receipt` and `orders.senders.Sender` come in pairs: 3 kinds have a class in each, `Email`, `Post`, `Sms`
  --> src/orders/receipts.py:1:1
  = note: the history: 2 commits of the last 12 months changed its code, 2 of them in 2 or more of its 2 modules
  ...
  = note: merge each pair into one class, or let each class of one hierarchy hold one of the other as a part (Bridge)
```

## Limits

- deslopy reads source code. It does not see compiled types such as `torch.dtype`, or attributes
  that code makes at run time with `setattr` or `__getattr__`.
- The lints that read comments can be wrong: `(S3)` can be a storage service. Allow those.
- The Python version is the environment's. Without an environment, it is the newest that ty knows.
- deslopy reads the syntax that its ty version knows. It names each file that it cannot parse,
  and reads the rest.
- [docs/lints.md](https://github.com/PSilvestre/deslopy/blob/main/docs/lints.md) gives the limits of each lint, and how deslopy reads Python.

## License

MIT. deslopy is inspired by [deslop-please](https://github.com/deterministic-machines/deslop-please),
by Deterministic Machines, Inc., also MIT. Its graph, lints and report are adapted from it.
