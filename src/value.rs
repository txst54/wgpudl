//! Runtime values. Numbers are f64; vectors, quaternions and matrices are f32. Lists of numbers or of equal-sized
//! vectors are stored packed, so they upload to the GPU without conversion.
use crate::lang::{
    ast::{Class, FnDef},
    Error, R,
};
use crate::math::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

#[derive(Clone, Default)]
pub enum V {
    #[default]
    Nil,
    Bool(bool),
    Num(f64),
    Vec(u8, [f32; 4]),
    Quat(Q),
    Str(Rc<str>),
    Mat(Rc<Mat>),
    List(Rc<List>),
    Map(Rc<Map>),
    Obj(Rc<Obj>),
    Class(Rc<Class>),
    Fn(Rc<Closure>),
    Builtin(u16),
    Native(Rc<dyn Native>),
}

pub enum Mat {
    M3(M3),
    M4(M4),
}
pub struct Closure {
    pub def: Rc<FnDef>,
    pub caught: Vec<V>,
    pub this: Option<Rc<Obj>>,
}
pub struct Obj {
    pub class: Rc<Class>,
    pub fields: RefCell<Vec<V>>,
}

impl Obj {
    pub(crate) fn check_field(&self, k: usize) -> R<()> {
        if let Some(t) = &self.class.field_types[k] {
            t.check(&self.fields.borrow()[k], &self.class.fields[k])?;
        }
        Ok(())
    }
}

thread_local!(static IDS: Cell<u64> = const { Cell::new(1) });
/// A process-unique id; never reused, so GPU caches can key on it.
pub fn fresh_id() -> u64 {
    IDS.with(|c| {
        let v = c.get();
        c.set(v + 1);
        v
    })
}

/// `id` + `version` identify the contents for GPU upload caching.
pub struct List {
    pub data: RefCell<Items>,
    pub id: u64,
    pub version: Cell<u64>,
    // Integral range checks on a packed array can be reused until the next mutation.
    pub(crate) integer_check: Cell<Option<(u64, bool)>>,
    /** Id of the list whose GPU contents this one starts from. */
    pub from: Cell<u64>,
}
pub enum Items {
    Nums(Vec<f64>),
    Vecs(u8, Vec<f32>),
    Any(Vec<V>),
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Key {
    Num(u64),
    Vec(u8, [u32; 4]),
    Str(Rc<str>),
    Bool(bool),
    Ref(usize),
}

/// Insertion-ordered dictionary.
#[derive(Default)]
pub struct Map {
    pub keys: RefCell<Vec<V>>,
    pub vals: RefCell<Vec<V>>,
    pub ix: RefCell<HashMap<Key, usize>>,
}

/// Host objects: cameras, rigs, GPU targets, and anything a Rust embedder registers.
pub trait Native {
    fn kind(&self) -> &'static str;
    fn get(&self, _name: &str) -> Option<V> {
        None
    }
    fn set(&self, _name: &str, _v: V) -> bool {
        false
    }
    fn call(&self, _name: &str, _args: &CallArgs) -> Option<R<V>> {
        None
    }
    /// False when the object never changes, so values derived from it can be cached.
    fn mutable(&self) -> bool {
        true
    }
    fn as_any(&self) -> &dyn std::any::Any;
}

#[derive(Default)]
pub struct CallArgs {
    pub pos: Vec<V>,
    pub named: Vec<(Rc<str>, V)>,
    pub line: usize,
}

impl CallArgs {
    pub fn get(&self, i: usize, name: &str) -> Option<&V> {
        self.named.iter().find(|n| &*n.0 == name).map(|n| &n.1).or_else(|| self.pos.get(i))
    }
    pub fn err<T>(&self, m: impl Into<String>) -> R<T> {
        Err(Error::new(self.line, m))
    }
    pub fn want(&self, i: usize, name: &str) -> R<&V> {
        self.get(i, name).map_or_else(|| self.err(format!("missing argument `{name}`")), Ok)
    }
    pub fn num(&self, i: usize, name: &str) -> R<f64> {
        let v = self.want(i, name)?;
        v.num().map_or_else(|| self.err(format!("`{name}` should be a number, got {}", v.kind())), Ok)
    }
    pub fn num_or(&self, i: usize, name: &str, d: f64) -> R<f64> {
        if self.get(i, name).is_some() {
            self.num(i, name)
        } else {
            Ok(d)
        }
    }
    pub fn v3(&self, i: usize, name: &str) -> R<V3> {
        let v = self.want(i, name)?;
        v.v3().map_or_else(|| self.err(format!("`{name}` should be a vec3, got {}", v.kind())), Ok)
    }
    pub fn v3_or(&self, i: usize, name: &str, d: V3) -> R<V3> {
        if self.get(i, name).is_some() {
            self.v3(i, name)
        } else {
            Ok(d)
        }
    }
    pub fn str(&self, i: usize, name: &str) -> R<Rc<str>> {
        match self.want(i, name)? {
            V::Str(s) => Ok(s.clone()),
            v => self.err(format!("`{name}` should be a string, got {}", v.kind())),
        }
    }
    pub fn flag(&self, name: &str, d: bool) -> bool {
        self.named.iter().find(|n| &*n.0 == name).map_or(d, |n| n.1.truthy())
    }
}

impl V {
    pub fn str(s: &str) -> V {
        V::Str(s.into())
    }
    pub fn v3_of(v: V3) -> V {
        V::Vec(3, [v[0], v[1], v[2], 0.0])
    }
    pub fn v2_of(a: f64, b: f64) -> V {
        V::Vec(2, [a as f32, b as f32, 0.0, 0.0])
    }
    pub fn m4(m: M4) -> V {
        V::Mat(Rc::new(Mat::M4(m)))
    }
    pub fn m3(m: M3) -> V {
        V::Mat(Rc::new(Mat::M3(m)))
    }
    pub fn list(v: Vec<V>) -> V {
        V::List(Rc::new(List::new(Items::pack(v))))
    }
    pub fn nums(v: Vec<f64>) -> V {
        V::List(Rc::new(List::new(Items::Nums(v))))
    }
    pub fn vecs(n: u8, v: Vec<f32>) -> V {
        V::List(Rc::new(List::new(Items::Vecs(n, v))))
    }
    pub fn map(v: Vec<(&str, V)>) -> V {
        let m = Map::default();
        for (k, x) in v {
            m.set(V::str(k), x);
        }
        V::Map(Rc::new(m))
    }
    pub fn native<T: Native + 'static>(t: T) -> V {
        V::Native(Rc::new(t))
    }
    pub fn downcast<T: 'static>(&self) -> Option<&T> {
        if let V::Native(n) = self {
            n.as_any().downcast_ref()
        } else {
            None
        }
    }
    pub fn num(&self) -> Option<f64> {
        match self {
            V::Num(n) => Some(*n),
            V::Bool(b) => Some(*b as u8 as f64),
            _ => None,
        }
    }
    pub fn v3(&self) -> Option<V3> {
        match self {
            V::Vec(n, v) if *n >= 3 => Some([v[0], v[1], v[2]]),
            _ => None,
        }
    }
    pub fn v4(&self) -> Option<[f32; 4]> {
        match self {
            V::Vec(4, v) | V::Quat(v) => Some(*v),
            V::Vec(3, v) => Some([v[0], v[1], v[2], 1.0]),
            _ => None,
        }
    }
    pub fn truthy(&self) -> bool {
        match self {
            V::Nil => false,
            V::Bool(b) => *b,
            V::Num(n) => *n != 0.0,
            V::Str(s) => !s.is_empty(),
            V::List(l) => l.data.borrow().len() > 0,
            V::Vec(n, v) => v[..*n as usize].iter().any(|x| *x != 0.0),
            _ => true,
        }
    }
    pub fn kind(&self) -> String {
        match self {
            V::Nil => "nil".into(),
            V::Bool(_) => "a boolean".into(),
            V::Num(_) => "a number".into(),
            V::Vec(n, _) => format!("a vec{n}"),
            V::Quat(_) => "a quaternion".into(),
            V::Str(_) => "a string".into(),
            V::Mat(m) => (if matches!(**m, Mat::M3(_)) { "a mat3" } else { "a mat4" }).into(),
            V::List(_) => "a list".into(),
            V::Map(_) => "a map".into(),
            V::Obj(o) => format!("a {}", o.class.name),
            V::Class(c) => format!("class {}", c.name),
            V::Fn(_) | V::Builtin(_) => "a function".into(),
            V::Native(n) => format!("a {}", n.kind()),
        }
    }
    pub fn key(&self) -> Key {
        match self {
            V::Num(n) => Key::Num(if *n == 0.0 { 0 } else { n.to_bits() }),
            V::Vec(n, v) => Key::Vec(*n, v.map(|x| if x == 0.0 { 0 } else { x.to_bits() })),
            V::Quat(v) => Key::Vec(9, v.map(f32::to_bits)),
            V::Str(s) => Key::Str(s.clone()),
            V::Bool(b) => Key::Bool(*b),
            V::Nil => Key::Ref(0),
            V::List(l) => Key::Ref(Rc::as_ptr(l) as *const u8 as usize),
            V::Obj(o) => Key::Ref(Rc::as_ptr(o) as *const u8 as usize),
            V::Map(o) => Key::Ref(Rc::as_ptr(o) as *const u8 as usize),
            V::Native(o) => Key::Ref(Rc::as_ptr(o) as *const u8 as usize),
            V::Mat(o) => Key::Ref(Rc::as_ptr(o) as *const u8 as usize),
            V::Fn(o) => Key::Ref(Rc::as_ptr(o) as *const u8 as usize),
            V::Class(o) => Key::Ref(Rc::as_ptr(o) as *const u8 as usize),
            V::Builtin(s) => Key::Ref(*s as usize),
        }
    }
}

impl PartialEq for V {
    fn eq(&self, o: &V) -> bool {
        match (self, o) {
            (V::List(a), V::List(b)) => {
                Rc::ptr_eq(a, b) || {
                    let (a, b) = (a.data.borrow(), b.data.borrow());
                    a.len() == b.len() && (0..a.len()).all(|i| a.get(i) == b.get(i))
                }
            }
            (V::Mat(a), V::Mat(b)) => match (&**a, &**b) {
                (Mat::M3(a), Mat::M3(b)) => a == b,
                (Mat::M4(a), Mat::M4(b)) => a == b,
                _ => false,
            },
            (V::Num(a), V::Num(b)) => a == b,
            (V::Vec(n, a), V::Vec(m, b)) => n == m && a[..*n as usize] == b[..*n as usize],
            _ => self.key() == o.key(),
        }
    }
}

impl fmt::Display for V {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            V::Nil => write!(f, "nil"),
            V::Bool(b) => write!(f, "{b}"),
            V::Num(n) => write!(f, "{n}"),
            V::Str(s) => write!(f, "{s}"),
            V::Vec(n, v) => {
                write!(f, "({})", v[..*n as usize].iter().map(|x| x.to_string()).collect::<Vec<_>>().join(", "))
            }
            V::Quat(v) => write!(f, "quat{v:?}"),
            V::Mat(m) => match &**m {
                Mat::M3(m) => write!(f, "mat3{m:?}"),
                Mat::M4(m) => write!(f, "mat4{m:?}"),
            },
            V::List(l) => {
                let d = l.data.borrow();
                write!(f, "[")?;
                for i in 0..d.len().min(50) {
                    if i > 0 {
                        write!(f, ", ")?
                    }
                    write!(f, "{}", d.get(i))?
                }
                write!(f, "{}]", if d.len() > 50 { ", …" } else { "" })
            }
            V::Map(m) => {
                write!(f, "{{")?;
                for (i, (k, v)) in m.keys.borrow().iter().zip(m.vals.borrow().iter()).enumerate() {
                    if i > 0 {
                        write!(f, ", ")?
                    }
                    write!(f, "{k}: {v}")?
                }
                write!(f, "}}")
            }
            v => write!(f, "<{}>", v.kind()),
        }
    }
}
impl fmt::Debug for V {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{self}")
    }
}

impl Items {
    pub fn pack(v: Vec<V>) -> Items {
        match v.first() {
            Some(V::Num(_)) if v.iter().all(|x| matches!(x, V::Num(_))) => {
                Items::Nums(v.iter().map(|x| x.num().unwrap()).collect())
            }
            Some(V::Vec(n, _)) if v.iter().all(|x| matches!(x, V::Vec(m, _) if m == n)) => {
                let n = *n;
                let mut d = Vec::with_capacity(v.len() * n as usize);
                for x in &v {
                    if let V::Vec(_, c) = x {
                        d.extend_from_slice(&c[..n as usize])
                    }
                }
                Items::Vecs(n, d)
            }
            _ => Items::Any(v),
        }
    }
    pub fn len(&self) -> usize {
        match self {
            Items::Nums(v) => v.len(),
            Items::Vecs(n, v) => v.len() / *n as usize,
            Items::Any(v) => v.len(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn get(&self, i: usize) -> V {
        match self {
            Items::Nums(v) => V::Num(v[i]),
            Items::Any(v) => v[i].clone(),
            Items::Vecs(n, v) => {
                let n_ = *n as usize;
                let mut c = [0f32; 4];
                c[..n_].copy_from_slice(&v[i * n_..(i + 1) * n_]);
                V::Vec(*n, c)
            }
        }
    }
    fn loosen(&mut self) -> &mut Vec<V> {
        if !matches!(self, Items::Any(_)) {
            *self = Items::Any((0..self.len()).map(|i| self.get(i)).collect())
        }
        match self {
            Items::Any(v) => v,
            _ => unreachable!(),
        }
    }
    pub fn set(&mut self, i: usize, x: V) {
        match (&mut *self, &x) {
            (Items::Nums(v), V::Num(n)) => v[i] = *n,
            (Items::Vecs(n, v), V::Vec(m, c)) if n == m => {
                let n = *n as usize;
                v[i * n..(i + 1) * n].copy_from_slice(&c[..n])
            }
            _ => self.loosen()[i] = x,
        }
    }
    pub fn push(&mut self, x: V) {
        if self.len() == 0 {
            *self = Items::pack(vec![x]);
            return;
        }
        match (&mut *self, &x) {
            (Items::Nums(v), V::Num(n)) => v.push(*n),
            (Items::Vecs(n, v), V::Vec(m, c)) if n == m => v.extend_from_slice(&c[..*n as usize]),
            _ => self.loosen().push(x),
        }
    }
    /// Append another list's contents.
    pub fn extend(&mut self, o: &Items) {
        if self.is_empty() {
            *self = o.copy();
            return;
        }
        match (&mut *self, o) {
            (Items::Nums(a), Items::Nums(b)) => a.extend_from_slice(b),
            (Items::Vecs(n, a), Items::Vecs(m, b)) if n == m => a.extend_from_slice(b),
            _ => {
                for i in 0..o.len() {
                    self.push(o.get(i))
                }
            }
        }
    }
    pub fn copy(&self) -> Items {
        match self {
            Items::Nums(v) => Items::Nums(v.clone()),
            Items::Vecs(n, v) => Items::Vecs(*n, v.clone()),
            Items::Any(v) => Items::Any(v.clone()),
        }
    }
    pub fn slice(&self, a: usize, b: usize) -> Items {
        match self {
            Items::Nums(v) => Items::Nums(v[a..b].to_vec()),
            Items::Vecs(n, v) => Items::Vecs(*n, v[a * *n as usize..b * *n as usize].to_vec()),
            Items::Any(v) => Items::Any(v[a..b].to_vec()),
        }
    }
    pub fn iter(&self) -> impl Iterator<Item = V> + '_ {
        (0..self.len()).map(|i| self.get(i))
    }
    pub fn insert(&mut self, i: usize, x: V) {
        self.loosen().insert(i, x)
    }
    pub fn remove(&mut self, i: usize) -> V {
        let x = self.get(i);
        match self {
            Items::Nums(v) => {
                v.remove(i);
            }
            Items::Any(v) => {
                v.remove(i);
            }
            Items::Vecs(n, v) => {
                let n = *n as usize;
                v.drain(i * n..(i + 1) * n);
            }
        }
        x
    }
}

impl List {
    pub fn new(d: Items) -> List {
        List {
            integer_check: Cell::new(None),
            data: RefCell::new(d),
            id: fresh_id(),
            version: Cell::new(0),
            from: Cell::new(0),
        }
    }
    /// Run a mutation and mark GPU copies stale.
    pub fn edit<T>(&self, f: impl FnOnce(&mut Items) -> T) -> T {
        self.version.set(self.version.get() + 1);
        f(&mut self.data.borrow_mut())
    }
}
impl Drop for List {
    fn drop(&mut self) {
        crate::gpu::dropped(self.id)
    }
}
impl Map {
    pub fn copy(&self) -> Map {
        Map {
            keys: RefCell::new(self.keys.borrow().clone()),
            vals: RefCell::new(self.vals.borrow().clone()),
            ix: RefCell::new(self.ix.borrow().clone()),
        }
    }
    pub fn get(&self, k: &V) -> Option<V> {
        self.ix.borrow().get(&k.key()).map(|i| self.vals.borrow()[*i].clone())
    }
    pub fn get_str(&self, k: &str) -> Option<V> {
        self.ix.borrow().get(&Key::Str(k.into())).map(|i| self.vals.borrow()[*i].clone())
    }
    pub fn set(&self, k: V, v: V) {
        let key = k.key();
        let i = self.ix.borrow().get(&key).copied();
        match i {
            Some(i) => self.vals.borrow_mut()[i] = v,
            None => {
                self.ix.borrow_mut().insert(key, self.keys.borrow().len());
                self.keys.borrow_mut().push(k);
                self.vals.borrow_mut().push(v)
            }
        }
    }
    pub fn remove(&self, k: &V) -> Option<V> {
        let i = self.ix.borrow_mut().remove(&k.key())?;
        self.keys.borrow_mut().remove(i);
        let v = self.vals.borrow_mut().remove(i);
        for x in self.ix.borrow_mut().values_mut() {
            if *x > i {
                *x -= 1
            }
        }
        Some(v)
    }
}
