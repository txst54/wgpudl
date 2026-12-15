//! Slot-resolved syntax tree. Names are gone by the time the interpreter runs, except where shaders need them.
use crate::value::V;
use std::rc::Rc;

pub type Name = Rc<str>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    Named(Name),
    Array(Box<Type>, Option<usize>),
    Record(Name, Vec<(Name, Type)>),
}

#[derive(Debug, Clone)]
pub enum E {
    Lit(V),
    Typed(Box<E>, Type),
    Fmt(Vec<(String, Option<(E, Option<usize>)>)>),
    Local(usize),
    Global(usize),
    Derived(usize),
    Field(usize),
    This,
    /// A host-provided variable such as `time`.
    Var(Name),
    List(Vec<E>),
    Vector(Vec<E>),
    Map(Vec<(E, E)>),
    Comp(Box<E>, Vec<Clause>),
    Bin(Op, Box<E>, Box<E>),
    And(Box<E>, Box<E>),
    Or(Box<E>, Box<E>),
    Not(Box<E>),
    Neg(Box<E>),
    Range(Box<E>, Box<E>, bool),
    If(Box<E>, Box<E>, Box<E>),
    Index(Box<E>, Box<E>),
    Member(Box<E>, Name, Option<Swizzle>),
    Call(Box<E>, Args, usize),
    Method(Box<E>, Name, Args, usize),
    Lambda(Rc<FnDef>),
    /// `passes "a" -> "b"`: a chain of fullscreen passes wired by name.
    Passes(Vec<PassLit>),
}

#[derive(Debug, Clone)]
pub struct PassLit {
    pub label: Option<Name>,
    pub with: Vec<E>,
    pub named: Vec<(Name, E)>,
}

#[derive(Debug, Clone, Copy)]
pub struct Swizzle {
    pub n: u8,
    pub ix: [u8; 4],
}

#[derive(Debug, Clone)]
pub enum Clause {
    For(Vec<usize>, E),
    If(E),
}

#[derive(Debug, Default, Clone)]
pub struct Args {
    pub pos: Vec<E>,
    pub named: Vec<(Name, E)>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    In,
}

#[derive(Debug)]
pub enum S {
    Expr(E),
    Let(usize, E),
    /// `let a, b = pair`
    LetMany(Vec<usize>, E),
    Assign(E, Option<Op>, E),
    /// `name := expr`: recomputed when a global it read changes.
    Derive(usize, Rc<E>),
    If(Vec<(E, Vec<St>)>, Vec<St>),
    For(Vec<usize>, E, Vec<St>),
    While(E, Vec<St>),
    Return(Option<E>),
    Break,
    Continue,
    Draw(Rc<DrawSt>),
    Dispatch(Rc<DrawSt>),
    /// `run passes, name: value`
    Run(Rc<DrawSt>),
    Gpu(Rc<GpuLoop>),
}

/// `gpu for vars in over: body`
#[derive(Debug)]
pub struct GpuLoop {
    pub vars: Vec<usize>,
    pub over: E,
    pub body: Vec<St>,
    pub line: usize,
}

#[derive(Debug)]
pub struct St {
    pub line: usize,
    pub s: S,
}

/// `draw what with shaders to target, name: value, ...` and `dispatch shader over n, ...`.
#[derive(Debug)]
pub struct DrawSt {
    pub what: E,
    pub with: Vec<E>,
    pub to: Option<E>,
    pub named: Vec<(Name, E)>,
    /// Locals visible at the call site, so shader inputs can bind to them by name.
    pub scope: Vec<(Name, usize)>,
    pub line: usize,
}

#[derive(Debug)]
pub struct FnDef {
    pub name: Name,
    pub local_types: std::collections::HashMap<usize, Type>,
    pub param_types: Vec<Option<Type>>,
    pub return_type: Option<Type>,
    pub params: Vec<(Name, Option<E>)>,
    pub slots: usize,
    /// (slot in the enclosing frame, slot in ours)
    pub captures: Vec<(usize, usize)>,
    pub body: Vec<St>,
    pub memo: bool,
}

#[derive(Debug)]
pub struct Class {
    pub name: Name,
    pub fields: Vec<Name>,
    pub field_types: Vec<Option<Type>>,
    /// Constructor: parameters are the first fields, then the class body runs.
    pub init: Rc<FnDef>,
    pub methods: std::cell::OnceCell<Vec<Rc<FnDef>>>,
}

#[derive(Debug)]
pub struct Handler {
    pub event: Name,
    pub filter: Vec<V>,
    pub body: Rc<FnDef>,
}

#[derive(Debug)]
pub struct Param {
    pub global: usize,
    pub label: String,
    pub init: E,
    pub range: Option<(E, E)>,
    pub options: Option<E>,
    pub line: usize,
}

#[derive(Debug, Default)]
pub struct Program {
    pub types: std::collections::HashMap<String, Type>,
    pub global_types: std::collections::HashMap<usize, Type>,
    /// Named passes whose previous frame is requested anywhere in this program.
    pub history: std::collections::HashSet<usize>,
    pub globals: Vec<Name>,
    pub main: Option<Rc<FnDef>>,
    pub fns: Vec<(usize, Rc<FnDef>)>,
    pub classes: Vec<(usize, Rc<Class>)>,
    pub handlers: Vec<Handler>,
    pub params: Vec<Param>,
    /// Top-level `draw` / `dispatch` statements: the implicit frame body.
    pub frame: Option<Rc<FnDef>>,
    /// Every string literal, so assets can be fetched before `main` runs.
    pub strings: Vec<String>,
    /// The ones used as shader names.
    pub shaders: Vec<String>,
    pub shader_scopes: std::collections::HashMap<String, String>,
    pub embedded: std::collections::HashMap<String, String>,
}
