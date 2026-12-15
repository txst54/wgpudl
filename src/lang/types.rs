//! CPU contracts. Packed lists can usually be checked without visiting their elements.
use super::{ast::Type, Error, R};
use crate::value::{Items, Mat, V};

impl std::fmt::Display for Type {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Named(n) | Self::Record(n, _) => f.write_str(n),
            Self::Array(t, None) => write!(f, "{t}[]"),
            Self::Array(t, Some(n)) => write!(f, "{t}[{n}]"),
        }
    }
}

fn number(n: &str, x: f64) -> bool {
    match n {
        "float" | "double" => true,
        "int" => x == x as i32 as f64,
        "uint" => x == x as u32 as f64,
        _ => false,
    }
}

impl Type {
    pub(super) fn builtin(n: &str) -> bool {
        matches!(
            n,
            "float"
                | "double"
                | "int"
                | "uint"
                | "vec2"
                | "vec3"
                | "vec4"
                | "ivec2"
                | "ivec3"
                | "ivec4"
                | "uvec2"
                | "uvec3"
                | "uvec4"
                | "bool"
                | "string"
                | "void"
                | "quat"
                | "mat2"
                | "mat3"
                | "mat4"
                | "Mesh"
                | "Camera"
                | "Rig"
                | "Target"
                | "Texture"
                | "Buffer"
                | "Passes"
        )
    }
    pub(crate) fn check(&self, v: &V, context: &str) -> R<()> {
        if self.accepts(v) {
            Ok(())
        } else {
            Err(Error::new(0, format!("{context} expected {self}, got {}", v.kind())))
        }
    }
    fn accepts(&self, v: &V) -> bool {
        match (self, v) {
            (Self::Array(elem, size), V::List(l)) => {
                let data = l.data.borrow();
                if size.is_some_and(|n| n != data.len()) {
                    return false;
                }
                if data.is_empty() {
                    return true;
                }
                match (&**elem, &*data) {
                    (Self::Named(t), Items::Nums(vals)) => {
                        if matches!(&**t, "float" | "double") {
                            return true;
                        }
                        if !matches!(&**t, "int" | "uint") {
                            return false;
                        }
                        let stamp = Some((l.version.get(), &**t == "uint"));
                        if l.integer_check.get() == stamp {
                            return true;
                        }
                        if !vals.iter().all(|x| number(t, *x)) {
                            return false;
                        }
                        l.integer_check.set(stamp);
                        true
                    }
                    (Self::Named(t), Items::Vecs(d, _)) if t.starts_with("vec") => t.as_bytes()[3] == b'0' + d,
                    (_, Items::Any(items)) => items.iter().all(|x| elem.accepts(x)),
                    _ => (0..data.len()).all(|i| elem.accepts(&data.get(i))),
                }
            }
            (Self::Record(_, fields), V::Map(m)) => {
                fields.len() == m.keys.borrow().len()
                    && fields.iter().all(|(k, t)| m.get_str(k).is_some_and(|v| t.accepts(&v)))
            }
            (Self::Named(n), v) => match v {
                V::Nil => &**n == "void",
                V::Bool(_) => &**n == "bool",
                V::Num(x) => number(n, *x),
                V::Vec(d, x) => {
                    let Some((kind, len)) = n.split_once("vec") else { return false };
                    len.as_bytes() == [b'0' + d]
                        && match kind {
                            "" => true,
                            "i" | "u" => x[..*d as usize]
                                .iter()
                                .all(|v| number(if kind == "i" { "int" } else { "uint" }, *v as f64)),
                            _ => false,
                        }
                }
                V::Mat(m) => matches!((&**n, &**m), ("mat3", Mat::M3(_)) | ("mat4", Mat::M4(_))),
                V::Quat(_) => &**n == "quat",
                V::Str(_) => &**n == "string",
                V::Obj(o) => o.class.name == *n,
                V::Native(obj) => {
                    n.eq_ignore_ascii_case(obj.kind()) || (&**n == "Passes" && obj.kind() == "pass chain")
                }
                _ => false,
            },
            _ => false,
        }
    }
}
