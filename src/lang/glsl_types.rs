//! Expose script records in embedded GLSL. Virtual includes let the existing
//! shader linker emit dependencies in order and only once per shader stage.
use super::ast::{Program, Type};
use std::collections::HashMap;

type Files = HashMap<String, String>;

fn declaration(ty: &Type, field: &str, context: Option<(&mut String, &mut Files)>) -> Result<String, String> {
    let mut suffix = String::new();
    let mut base = ty;
    while let Type::Array(elem, len) = base {
        let Some(n) = len else {
            return Err(format!("{field} needs a fixed array length for GLSL"));
        };
        suffix.push_str(&format!("[{n}]"));
        base = elem;
    }
    let glsl = match base {
        Type::Record(child, _) => {
            let Some((deps, files)) = context else {
                return Err(format!("struct uniform `{field}` is unsupported"));
            };
            include(base, deps, files)?;
            child.rsplit('.').next().unwrap()
        }
        Type::Named(t) => match t.as_ref() {
            "float" | "int" | "uint" | "bool" | "vec2" | "vec3" | "vec4" | "ivec2" | "ivec3" | "ivec4" | "uvec2"
            | "uvec3" | "uvec4" | "mat2" | "mat3" | "mat4" => t.as_ref(),
            _ => return Err(format!("{field} has unsupported GLSL type `{t}`")),
        },
        Type::Array(..) => unreachable!(),
    };
    Ok(format!("{glsl} {field}{suffix}"))
}

fn include(ty: &Type, out: &mut String, files: &mut Files) -> Result<(), String> {
    let Type::Record(name, fields) = ty else {
        return Err("#type expects a script struct".into());
    };
    let file = format!(".types.{name}.glsl");
    out.push_str(&format!("#include \"{file}\"\n"));
    let path = format!("shaders/{file}");
    if files.contains_key(&path) {
        return Ok(());
    }
    let mut deps = String::new();
    let mut decl = format!("struct {} {{", name.rsplit('.').next().unwrap());
    for (field, ty) in fields {
        let member = declaration(ty, field, Some((&mut deps, files))).map_err(|err| format!("{name}.{err}"))?;
        decl.push_str(&format!(" {member};"));
    }
    files.insert(path, format!("{deps}{decl} }};\n"));
    Ok(())
}

pub(crate) fn expand(prog: &mut Program) -> Result<(), String> {
    let mut files = Files::new();
    for (path, src) in &mut prog.embedded {
        if !path.ends_with(".glsl") || !(src.contains("#type") || src.contains("#channel") || src.contains("#uniform"))
        {
            continue;
        }
        let scope = prog.shader_scopes.get(path).map(String::as_str).unwrap_or("");
        let mut out = String::new();
        for (i, line) in crate::shader::strip_comments(src).lines().enumerate() {
            let mut words = line.split_whitespace();
            let directive = words.next();
            let error = |msg: String| format!("{path}:{}: {msg}", i + 1);
            if directive == Some("#uniform") {
                for field in line.trim().strip_prefix("#uniform").unwrap().split(',').map(str::trim) {
                    let key = format!("{scope}{field}");
                    let ty = prog
                        .globals
                        .iter()
                        .position(|n| n.as_ref() == key)
                        .and_then(|g| prog.global_types.get(&g))
                        .ok_or_else(|| error(format!("#uniform needs a typed global `{key}`")))?;
                    let decl = declaration(ty, field, None).map_err(error)?;
                    out.push_str(&format!("uniform {decl};\n"));
                }
                continue;
            }
            if matches!(directive, Some("#type" | "#channel")) {
                let name = words.next().unwrap_or_default();
                let explicit = directive == Some("#type");
                if explicit && (name.is_empty() || words.next().is_some()) {
                    return Err(error("expected #type Name".into()));
                }
                let key = format!("{scope}{name}");
                if let Some(ty) = prog.types.get(&key) {
                    if !explicit {
                        let channel = words.next().ok_or_else(|| error("expected #channel Type name".into()))?;
                        if words.next().is_some() {
                            return Err(error("expected #channel Type name".into()));
                        }
                        let decl = declaration(ty, channel, Some((&mut out, &mut files))).map_err(error)?;
                        out.push_str(&format!("#channel {decl}\n"));
                        continue;
                    }
                    include(ty, &mut out, &mut files).map_err(error)?;
                } else if explicit {
                    return Err(error(format!("unknown script struct `{key}`")));
                }
                if explicit {
                    continue;
                }
            }
            out.push_str(line);
            out.push('\n');
        }
        *src = out;
    }
    prog.embedded.extend(files);
    Ok(())
}
