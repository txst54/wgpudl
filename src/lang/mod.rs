//! The wgpudl language: indentation-structured source -> tokens -> slot-resolved AST.
pub mod ast;
pub mod glsl_types;
pub mod lex;
pub mod modules;
pub mod parse;
mod types;

/// A diagnostic pointing at a source line (1-based; 0 = unknown).
#[derive(Debug, Clone)]
pub struct Error {
    pub line: usize,
    pub msg: String,
}

impl Error {
    pub fn new(line: usize, msg: impl Into<String>) -> Self {
        Error { line, msg: msg.into() }
    }
    /// `file:line: message` followed by the offending line.
    pub fn render(&self, file: &str, src: &str) -> String {
        match src.lines().nth(self.line.wrapping_sub(1)) {
            Some(l) => format!("{file}:{}: {}\n    {}", self.line, self.msg, l.trim()),
            None => format!("{file}: {}", self.msg),
        }
    }
}
pub type R<T> = Result<T, Error>;
