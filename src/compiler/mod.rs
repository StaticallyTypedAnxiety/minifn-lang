// The old line-based parser is disconnected from the build because the
// tokenizer no longer produces `LineOfCode`. parser.rs is kept for reference;
// re-enable this once the new parser is written.
pub mod parser;
pub mod token;
