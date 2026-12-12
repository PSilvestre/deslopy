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
    ($($rule:ident, $name:literal, $level:ident, $description:literal;)*) => {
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
    ModuleCycle, "module-cycle", Error, "Modules depend on each other in a cycle";
    Tangle, "tangle", Error, "Items depend on each other in a cycle across modules or beyond what fits in mind";
    FieldLeak, "field-leak", Error, "A class attribute is worked on outside its class";
    Navigation, "navigation", Warn, "Code outside a class reaches through one of its parts";
    ShallowModule, "shallow-module", Error, "A module exposes too much of its interface relative to what it hides";
    WideDirectory, "wide-directory", Error, "A directory holds too many files and subdirectories";
    LongFile, "long-file", Error, "A source file exceeds the maximum line count";
    CompatShim, "compat-shim", Error, "Code is kept only for old callers";
    OverValidation, "over-validation", Error, "A function checks for a value that no caller passes";
    CommentNoise, "comment-noise", Error, "A comment points elsewhere, keeps history or repeats its code";
    LoneInterface, "lone-interface", Warn, "An interface has one implementation";
    TemporalInterface, "temporal-interface", Error, "A class makes its callers call its methods in an order";
    LiteralFlag, "literal-flag", Error, "A function branches on a boolean that each call writes as a literal";
    PassThroughParameter, "pass-through-parameter", Warn, "Functions in a row hand a parameter on, and none of them uses it";
    WideClass, "wide-class", Error, "A class sets up more attributes than a reader can follow";
    RepeatedSwitch, "repeated-switch", Warn, "Several functions switch on the same kinds";
    CopiedOverride, "copied-override", Warn, "Sibling classes repeat the same statements in an override";
    ParallelHierarchy, "parallel-hierarchy", Warn, "The subclasses of two classes come in pairs";
    WallOfText, "wall-of-text", Warn, "Text in the README, a comment or a docstring that a reader cannot scan";
    TimeInTest, "time-in-test", Error, "A test waits for real time to pass, or reads the real clock";
    RepeatedOperation, "repeated-operation", Off, "Independent clients repeat an operation on the same type";
    DataClump, "data-clump", Off, "Several parameters travel together through multiple calls";
    UnusedReturn, "unused-return-value", Off, "All known production calls discard a private function’s result";
    RepeatedTraversal, "repeated-traversal", Off, "Methods repeat the same traversal of their children";
    RepeatedAdapter, "repeated-adapter", Off, "Functions repeat a capability check and its fallback";
    ConstructorFamily, "constructor-family", Off, "Separate switches choose matching families of constructors";
    DataclassCopy, "dataclass-copy", Off, "A second constructor changes one dataclass field";
    RepeatedStateScope, "repeated-state-scope", Off, "Methods save and restore the same temporary state";
    RepeatedProperty, "repeated-property", Off, "Properties repeat the same mapping access";
    RepeatedHandlerChain, "repeated-handler-chain", Off, "Functions repeat the same ordered handlers";
    EmptyClaim, "empty-claim", Off, "The README makes a promotional claim without supporting detail";
    RepeatedPitch, "repeated-pitch", Off, "The README repeats a description across sections";
    SectionBloat, "section-bloat", Off, "Several short README sections could form one list";
    BuriedQuickstart, "buried-quickstart", Off, "The first example follows a long introduction";
    BadgeSoup, "badge-soup", Off, "A cluster of badges crowds the README";
}
