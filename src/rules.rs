//! Each rule has one position in the report, one name and one default level.

/// The most first: a report shows the errors first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Level {
    Error,
    Warn,
    Off,
}

impl Level {
    /// `error`, `warning` or `none`, as SARIF and rustc write it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Warn => "warning",
            Level::Off => "none",
        }
    }
}

macro_rules! rules {
    ($($rule:ident, $name:literal, $level:ident, $description:literal
        $(=> $kind:ident, $places:literal, $help:literal)*
        $(select $extra:ident, $also:literal, $hint:literal)?;
    )*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        pub(crate) enum Smell { $($($kind,)* $($extra,)?)* }

        impl Smell {
            pub(crate) const SELECTABLE: &'static [Self] = &[$($(Self::$extra,)?)*];

            pub(crate) fn report(self) -> (Lint, &'static str, &'static str) {
                match self {
                    $(
                        $(Self::$kind => (Lint::$rule, $places, $help),)*
                        $(Self::$extra => (Lint::$rule, $also, $hint),)?
                    )*
                }
            }
        }

        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        pub(crate) enum Lint { $($rule,)* }

        impl Lint {
            pub(crate) const ALL: &'static [Self] = &[$(Self::$rule,)*];

            pub(crate) fn parse(name: &str) -> Option<Self> {
                match name { $($name => Some(Self::$rule),)* _ => None }
            }

            pub(crate) fn name(self) -> &'static str {
                match self { $(Self::$rule => $name,)* }
            }

            pub(crate) fn level(self) -> Level {
                match self { $(Self::$rule => Level::$level,)* }
            }

            pub(crate) fn description(self) -> &'static str {
                match self { $(Self::$rule => $description,)* }
            }
        }
    };
}

rules! {
    InvariantWrite, "invariant-write", Error, "Code outside the declared writers changes a protected field"
        => InvariantWrite, "also at", "route the update through a declared writer";
    InvariantRead, "invariant-read", Error, "Code outside the declared readers reads a protected field"
        => InvariantRead, "also at", "use the operation that owns this decision";
    InvariantEscape, "invariant-escape", Warn, "A method returns a protected mutable container directly"
        => InvariantEscape, "also at", "return an immutable view or expose the operation the caller needs";
    ImmutableField, "immutable-field", Error, "Code changes a protected field outside initialization"
        => ImmutableField, "also at", "set the field on the new instance in its initializer";
    InvariantConstruction, "invariant-construction", Error, "Code constructs a protected type outside its declared factories"
        => InvariantConstruction, "also at", "use a declared factory so it can enforce the guarantee";
    ForbiddenCall, "forbidden-call", Error, "Code calls a forbidden operation within the declared boundary"
        => ForbiddenCall, "also at", "use the supported operation for this boundary";
    StaleInvariant, "stale-invariant", Error, "An invariant names a missing, ambiguous or unsuitable symbol"
        => StaleInvariant, "also at", "check the symbol and its role in the guarantee";
    DuplicateInvariant, "duplicate-invariant", Error, "Two files declare the same invariant ID"
        => DuplicateInvariant, "also at", "keep one declaration at the narrowest shared boundary";
    UncheckedInvariant, "unchecked-invariant", Warn, "An invariant has no test or names a missing test"
        => UncheckedInvariant, "also at", "name a test that exercises the guarantee through the public API";
    UnknownInvariant, "unknown-invariant", Error, "A reliance comment names an unknown invariant"
        => UnknownInvariant, "also at", "correct the ID or restore the guarantee before relying on it";
    RedundantSort, "redundant-sort", Off, "A consumer sorts a field declared sorted"
        => RedundantSort, "also at", "check the ordering and preserve any required copy";
    RedundantDedup, "redundant-dedup", Off, "A consumer counts distinct values in a field declared unique"
        => RedundantDedup, "also at", "check equality semantics before counting the field directly";
    RedundantGuard, "redundant-guard", Off, "A consumer checks a declared field guarantee again"
        => RedundantGuard, "also at", "keep input validation and check failure paths before removing the guard";
    RedundantCopy, "redundant-copy", Off, "A consumer copies a field declared immutable"
        => RedundantCopy, "also at", "check identity and ownership before sharing the value";
    RedundantNormalization, "redundant-normalization", Off, "A consumer normalizes a field already in the declared form"
        => RedundantNormalization, "also at", "check the writer and use its canonical value";
    UnusedPermission, "unused-permission", Off, "A permitted operation has no resolved use"
        select UnusedPermission, "also at", "check indirect calls before removing this permission";
    StaleDependent, "stale-dependent", Off, "A dependent has no resolved path to the guarantee"
        select StaleDependent, "also at", "review indirect uses before removing this dependent";
    InvariantBypass, "invariant-bypass", Off, "A local alias can bypass field ownership"
        => InvariantBypass, "also at", "keep changes inside the owner and avoid returning mutable aliases";
    UnprotectedConstruction, "unprotected-construction", Off, "A direct allocation bypasses a protected factory"
        => UnprotectedConstruction, "also at", "restore through a declared factory and validate external data";
    InvariantWeakening, "invariant-weakening", Off, "A change relaxes an invariant"
        select InvariantWeakening, "also at", "check dependents before granting more access or removing a guarantee";
    ModuleCycle, "module-cycle", Error, "Modules depend on each other in a cycle";
    Tangle, "tangle", Error, "Items depend on each other in a cycle across modules or beyond what fits in mind";
    FieldLeak, "field-leak", Error, "A class attribute is worked on outside its class";
    Navigation, "navigation", Warn, "Code outside a class reaches through one of its parts";
    ShallowModule, "shallow-module", Error, "A module exposes too much of its interface relative to what it hides";
    WideDirectory, "wide-directory", Error, "A directory holds too many files and subdirectories";
    LongFile, "long-file", Error, "A source file exceeds the maximum line count";
    CompatShim, "compat-shim", Error, "Code explicitly marks a deprecation"
        => CompatShim, "also at", "check the support period and migrate callers before removal";
    CompatComment, "compat-comment", Off, "A declaration mentions compatibility with old callers"
        => CompatComment, "also at", "check whether callers still need this interface";
    OverValidation, "over-validation", Error, "A function checks for a value that no caller passes"
        => OverValidation, "its calls are at", "take None out of its type, and remove the checks for None"
        => DecidedCheck, "the same check is at", "the type and the check disagree: if the type is right, remove the check; if a value can break the type, fix the type, or check the value once where it enters the project and give it a type that says so"
        => AttributeCheck, "also at", "let the classes say it: an attribute in the class, or a method they override"
        => ImportGuard, "also at", "import it without the guard, and remove the code for its absence";
    CommentNoise, "comment-noise", Error, "A comment points elsewhere, keeps history or repeats its code"
        => CommentNoise, "also at", "say in words what the code means, or why it is so";
    LoneInterface, "lone-interface", Warn, "An interface has one implementation"
        => LoneInterface, "its implementation is at", "use the implementation in its place until a second one comes";
    TemporalInterface, "temporal-interface", Error, "A class makes its callers call its methods in an order"
        => TemporalInterface, "also at", "set it in `__init__`, or let one method do the steps in order";
    LiteralFlag, "literal-flag", Error, "A function branches on a boolean that each call writes as a literal"
        => LiteralFlag, "the calls that set it are at", "give each value its own function, or remove the branch that no call takes";
    PassThroughParameter, "pass-through-parameter", Warn, "Functions in a row hand a parameter on, and none of them uses it"
        => PassThrough, "it is handed on at", "let the function that uses it get it another way: from an object that it already has, or from one context object that the chain hands on in place of many values";
    WideClass, "wide-class", Error, "A class sets up more attributes than a reader can follow"
        => WideClass, "also at", "give each group of attributes that go together a class of its own";
    RepeatedSwitch, "repeated-switch", Warn, "Several functions switch on the same kinds"
        => TypeSwitch, "the others are at", "if the switches grow faster than the kinds, keep the functions and end each switch with `assert_never`, so that a type checker finds each switch that a new kind misses; if the kinds grow faster, give the base class a method for each switch, and let each subclass override it (the history tells which grows)"
        => MemberSwitch, "the others are at", "if the switches grow faster than the kinds, end each switch with `assert_never`; if the kinds grow faster, give each kind a class with a method for each switch (State or Strategy) (the history tells which grows)"
        => StringSwitch, "the others are at", "if the switches grow faster than the kinds, make the kinds an enum and end each switch with `assert_never`; if the kinds grow faster, give each kind a class with a method for each switch (State or Strategy) (the history tells which grows)";
    CopiedOverride, "copied-override", Warn, "Sibling classes repeat the same statements in an override"
        => CopiedOverride, "the others are at", "move the shared statements into the base class, and let each subclass override only the step that differs (Template Method)";
    ParallelHierarchy, "parallel-hierarchy", Warn, "The subclasses of two classes come in pairs"
        => ParallelHierarchy, "the other classes are at", "merge each pair into one class, or let each class of one hierarchy hold one of the other as a part (Bridge)";
    WallOfText, "wall-of-text", Warn, "Text in the README, a comment or a docstring that a reader cannot scan";
    TimeInTest, "time-in-test", Error, "A test waits for real time to pass, or reads the real clock"
        => TimeInTest, "it uses the clock at", "let the code tell the test its timing: give it something to wait on that says the work is done, or a clock that the test sets";
    UnreachableSubsystem, "unreachable-subsystem", Off, "Application entry points do not reach a group of related definitions"
        select UnreachableSubsystem, "the other definitions are at", "check external users, dynamic imports and plugin registration before removing this group";
    TestOnlyFunction, "test-only-function", Off, "Only tests call a public function in this project"
        select TestOnlyFunction, "tests call it at", "check external callers before moving a helper into the test suite";
    TestOnlyMethod, "test-only-method", Off, "Only tests call a public instance method in this project"
        select TestOnlyMethod, "tests call it at", "check external callers and dynamic dispatch before moving test logic out of the class";
    UnusedPublicMethod, "unused-public-method", Off, "A public method has no known use on a class with active clients"
        select UnusedPublicMethod, "clients use other methods at", "check external callers and dynamic dispatch before removing this method";
    CollapsibleAbstraction, "collapsible-abstraction", Off, "One client can bypass a forwarding class or a factory and its private interface"
        select CollapsibleAbstraction, "the other sites are at", "call the target directly if this layer has no separate contract";
    DeletionCandidate, "deletion-candidate", Off, "A private function, method, class or module has no known production use"
        select DeletionCandidate, "the helpers are at", "check imports, external entry points, reflection and side effects before deleting any definition";
    ForwardingChain, "forwarding-chain", Off, "A chain of private functions passes arguments unchanged"
        select ForwardingChain, "the next layers are at", "check caller keywords, import cycles and interface contracts before bypassing these functions";
    ConstantArgument, "constant-argument", Off, "Every known call passes the same literal"
        select ConstantArgument, "the calls are at", "consider keeping the constant in the function";
    UnusedParameter, "unused-parameter", Off, "A function does not read an incoming value"
        select UnusedParameter, "the calls are at", "remove the parameter and update callers while preserving argument side effects";
    SingleUseAbstraction, "single-use-abstraction", Off, "A private helper wraps one expression for one caller"
        select SingleUseAbstraction, "the call is at", "inline the expression if the name adds no meaning";
    DeadBranch, "dead-branch", Off, "All known calls select the same arm of a condition"
        select DeadBranch, "the calls are at", "check external callers before removing the unused arm";
    RedundantConversion, "redundant-conversion", Warn, "A list or tuple constructor repeats a conversion"
        select RedundantConversion, "also at", "keep only the constructor or literal that produces the required sequence";
    TemporaryList, "temporary-list", Off, "A tuple consumes a list comprehension"
        select TemporaryList, "also at", "a generator can reduce peak memory, but check speed and exception behavior";
    RepeatedOperation, "repeated-operation", Off, "Independent clients repeat an operation on the same type"
        select RepeatedOperation, "the other clients are at", "give the receiver one method for the shared operation";
    DataClump, "data-clump", Off, "Several parameters travel together through multiple calls"
        select DataClump, "the values travel through", "consider one value object for the group if the values describe one concept";
    UnusedReturn, "unused-return-value", Off, "All known production calls discard a private function’s result"
        select UnusedReturn, "the calls are at", "check whether callers missed the result, or simplify the return while preserving side effects";
    EmptyContextManager, "empty-context-manager", Off, "A private context manager only yields its input"
        select EmptyContextManager, "related sites are at", "consider contextlib.nullcontext if callers need only a context manager";
    RepeatedCleanup, "repeated-cleanup", Off, "Methods repeat the same resource cleanup and reset"
        select RepeatedCleanup, "related sites are at", "share the guarded cleanup and keep the order of operations";
    RepeatedErrorTranslation, "repeated-error-translation", Off, "Several handlers translate the same exception in the same way"
        select RepeatedErrorTranslation, "related sites are at", "share the translation if the callers need the same error and cause";
    UnpackedObject, "unpacked-object", Off, "Several calls pass the same fields of one object"
        select UnpackedObject, "related sites are at", "pass the object or put the call in one method on its class";
    FeatureEnvy, "feature-envy", Off, "An instance method ignores its receiver and works on another class"
        select FeatureEnvy, "related sites are at", "consider moving this operation to the class that owns the data";
    CallableClass, "callable-class", Off, "Clients construct a stateless class only to call its one operation"
        select CallableClass, "related sites are at", "use a function if callers do not need a distinct type";
    RepeatedDefault, "repeated-default", Off, "Functions repeat the same fallback for a missing field"
        select RepeatedDefault, "related sites are at", "share the default in one accessor";
    ScatteredInvariant, "scattered-invariant", Off, "Several modules reject the same value of a field"
        select ScatteredInvariant, "related sites are at", "keep the constraint with the type if all callers require it";
    ExclusiveFields, "exclusive-fields", Off, "An initializer requires exactly one of two optional fields"
        select ExclusiveFields, "related sites are at", "consider separate variants so invalid combinations cannot occur";
    RepeatedTransaction, "repeated-transaction", Off, "Functions repeat the same commit and rollback protocol"
        select RepeatedTransaction, "related sites are at", "share a context manager that preserves the transaction boundaries";
    RepeatedConstruction, "repeated-construction", Off, "Functions repeat a nested constructor call"
        select RepeatedConstruction, "related sites are at", "consider a named constructor for this combination";
    ManualDispatch, "manual-dispatch", Off, "Several functions map the same keys to the same operations"
        select ManualDispatch, "related sites are at", "share a dispatch table if it preserves the fallback and argument order";
    ChangeCoupling, "change-coupling", Off, "Related functions in separate modules repeatedly change together"
        select ChangeCoupling, "related sites are at", "check whether one module can own the shared decision";
    RepeatedTraversal, "repeated-traversal", Off, "Methods repeat the same traversal of their children"
        select RepeatedTraversal, "the other sites are at", "share an iterator that yields each node before it reads its children";
    RepeatedAdapter, "repeated-adapter", Off, "Functions repeat a capability check and its fallback"
        select RepeatedAdapter, "the other sites are at", "share the translation in one function, preserving its error handling";
    RepeatedBackend, "repeated-backend", Off, "Functions select the same backend modules for different operations"
        select RepeatedBackend, "the other sites are at", "share the backend selection and preserve each operation's arguments and errors";
    ConstructorFamily, "constructor-family", Off, "Separate switches choose matching families of constructors"
        select ConstructorFamily, "the other sites are at", "select the constructors together and pass each caller the constructor it needs";
    DataclassCopy, "dataclass-copy", Off, "A second constructor changes one dataclass field"
        select DataclassCopy, "also at", "consider dataclasses.replace for the changed field";
    RepeatedStateScope, "repeated-state-scope", Off, "Methods save and restore the same temporary state"
        select RepeatedStateScope, "also at", "share a context manager that restores the saved value on every exit";
    RepeatedProperty, "repeated-property", Off, "Properties repeat the same mapping access"
        select RepeatedProperty, "also at", "consider a shared descriptor that preserves field types and documentation";
    RepeatedHandlerChain, "repeated-handler-chain", Off, "Functions repeat the same ordered handlers"
        select RepeatedHandlerChain, "also at", "share the ordered calls and stop at the first result other than None";
    PassThroughLayer, "pass-through-layer", Warn, "A module forwards every function to one other module"
        select PassThroughLayer, "also at", "consider importing the target functions directly";
    SpeculativeGenerality, "speculative-generality", Warn, "Every known call selects the same branch of a private function"
        select SpeculativeGenerality, "its calls are at", "keep the selected behavior until another caller needs a choice";
    RedundantModel, "redundant-model", Warn, "A converter copies every field between identical dataclasses"
        select RedundantModel, "also at", "share a model if both types represent the same concept";
    UnnecessaryFactory, "unnecessary-factory", Warn, "A private function only forwards arguments to one constructor"
        select UnnecessaryFactory, "its calls are at", "consider calling the constructor directly";
    DuplicatePolicy, "duplicate-policy", Warn, "Functions in separate modules repeat the same decision"
        select DuplicatePolicy, "the others are at", "share the predicate if the decisions must change together";
    EmptyClaim, "empty-claim", Off, "The README makes a promotional claim without supporting detail";
    RepeatedPitch, "repeated-pitch", Off, "The README repeats a description across sections";
    SectionBloat, "section-bloat", Off, "Several short README sections could form one list";
    BuriedQuickstart, "buried-quickstart", Off, "The first example follows a long introduction";
    BadgeSoup, "badge-soup", Off, "A cluster of badges crowds the README";
}
