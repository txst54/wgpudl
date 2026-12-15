//! Resolve a graph of script imports before parsing. Line numbers index the
//! original source documents, even when a module is inserted between statements.
use super::{
    ast::Program,
    lex::{lex, T},
    Error, R,
};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct Sources {
    files: Vec<(usize, String, String)>,
    pub(crate) scopes: Vec<String>,
    pub(crate) aliases: HashSet<String>,
    pub(crate) shaders: HashMap<String, String>,
    pub(crate) embedded: HashMap<String, String>,
}
impl Sources {
    pub fn render(&self, mut e: Error) -> String {
        if let Some((offset, name, src)) = self.files.iter().rev().find(|(o, _, _)| e.line > *o).or(self.files.first())
        {
            e.line = e.line.saturating_sub(*offset);
            e.render(name, src)
        } else {
            e.msg
        }
    }
    pub(crate) fn scope(&self, line: usize) -> &str {
        self.scopes.get(line.wrapping_sub(1)).map(String::as_str).unwrap_or("")
    }
}

pub(crate) fn relative(parent: &str, path: &str) -> Result<String, String> {
    if path.starts_with('/') || path.contains(['\\', ':', '?', '#', '%', '\n']) || path.is_empty() {
        return Err(format!("expected a relative module path, got `{path}`"));
    }
    let mut parts = parent.split('/').collect::<Vec<_>>();
    parts.pop();
    for part in path.split('/') {
        match part {
            "." | "" => (),
            ".." => {
                parts.pop().ok_or_else(|| format!("path escapes the entry directory: {path}"))?;
            }
            _ => parts.push(part),
        }
    }
    Ok(parts.join("/"))
}

enum Directive {
    Import(String, Option<String>),
    Shader(String, String, bool),
}
type Token = (T, usize);
fn directive(t: &[Token]) -> R<Option<(Directive, usize)>> {
    let Some((T::Id(kw), line)) = t.first() else { return Ok(None) };
    if kw != "import" && kw != "shader" {
        return Ok(None);
    }
    let end = t.iter().position(|(t, _)| matches!(t, T::Newline | T::End)).unwrap_or(t.len());
    let d = match (kw.as_str(), &t[1..end]) {
        ("import", [(T::Str(path, true), _)]) => Directive::Import(path.clone(), None),
        ("import", [(T::Id(alias), _), (T::Id(from), _), (T::Str(path, true), _)]) if from == "from" => {
            Directive::Import(path.clone(), Some(alias.clone()))
        }
        ("shader", [(T::Id(name), _), (T::Op("="), _), (T::Str(body, quoted), _)]) => {
            Directive::Shader(name.clone(), body.clone(), !quoted)
        }
        ("import", _) => {
            return Err(Error::new(*line, "expected import \"file.gpu\" or import name from \"file.gpu\""))
        }
        _ => return Ok(None),
    };
    Ok(Some((d, end + 1)))
}

fn scan(src: &str, mut handle: impl FnMut(Option<Directive>, &[Token]) -> R<()>) -> R<()> {
    let t = lex(src)?;
    let (mut depth, mut start, mut i) = (0, 0, 0);
    while i < t.len() - 1 {
        match t[i].0 {
            T::Indent => depth += 1,
            T::Dedent => depth -= 1,
            _ => {}
        }
        if depth == 0 && (i == 0 || matches!(t[i - 1].0, T::Newline | T::Dedent)) {
            if let Some((d, n)) = directive(&t[i..])? {
                handle(None, &t[start..i])?;
                handle(Some(d), &t[i..i + n])?;
                i += n;
                start = i;
                continue;
            }
        }
        i += 1
    }
    handle(None, &t[start..i])
}

/// Used by asynchronous hosts to fetch sources. The linker repeats resolution
/// against the completed file cache, with the same lexer and path rules.
pub fn imports(path: &str, src: &str) -> Result<Vec<String>, String> {
    let mut deps = vec![];
    scan(src, |d, t| {
        if let Some(Directive::Import(p, _)) = d {
            deps.push(relative(path, &p).map_err(|m| Error::new(t[0].1, m))?);
        }
        Ok(())
    })
    .map_err(|e| e.render(path, src))?;
    Ok(deps)
}

#[derive(Default)]
struct Linker {
    sources: Sources,
    active: Vec<String>,
    done: HashSet<(String, String)>,
    tokens: Vec<Token>,
}
impl Linker {
    fn visit(&mut self, path: &str, src: &str, ns: &str, load: &dyn Fn(&str) -> Option<String>) -> Result<(), String> {
        if self.active.iter().any(|p| p == path) {
            return Err(format!("import cycle: {} -> {path}", self.active.join(" -> ")));
        }
        if self.active.len() >= 128 {
            return Err("module nesting exceeds 128".into());
        }
        if !self.done.insert((path.into(), ns.into())) {
            return Ok(());
        }
        self.active.push(path.into());
        let offset = self.sources.scopes.len();
        self.sources.files.push((offset, path.into(), src.into()));
        self.sources.scopes.resize(offset + src.matches('\n').count() + 1, ns.into());
        scan(src, |d, t| {
            let fail = |s| Error::new(t[0].1, s);
            match d {
                Some(Directive::Import(p, alias)) => {
                    let file = relative(path, &p).map_err(fail)?;
                    let scope = if let Some(a) = alias {
                        let child = format!("{ns}{a}.");
                        if !self.sources.aliases.insert(child.clone()) {
                            return Err(fail(format!("duplicate module alias `{a}`")));
                        }
                        child
                    } else {
                        ns.into()
                    };
                    let source = load(&file).ok_or_else(|| fail(format!("cannot load module `{file}`")))?;
                    self.visit(&file, &source, &scope, load).map_err(fail)?;
                }
                Some(Directive::Shader(name, body, inline)) => {
                    let key = format!("{ns}{name}");
                    let value = if inline {
                        let ext = if body.contains("@vertex") || body.contains("@compute") || body.contains("@fragment")
                        {
                            "wgsl"
                        } else {
                            "glsl"
                        };
                        let file = format!("shaders/{key}.{ext}");
                        self.sources.embedded.insert(file.clone(), body);
                        file
                    } else {
                        relative(path, &body).map_err(fail)?
                    };
                    if self.sources.shaders.insert(key.clone(), value).is_some() {
                        return Err(fail(format!("duplicate shader `{key}`")));
                    }
                }
                None => self.tokens.extend(t.iter().map(|(token, line)| (token.clone(), line + offset))),
            }
            Ok(())
        })
        .map_err(|e| e.render(path, src))?;
        self.active.pop();
        Ok(())
    }
}

/// The entry name is a display name. Imports are rooted at its containing directory.
pub fn link(name: &str, src: &str, load: &dyn Fn(&str) -> Option<String>) -> Result<(Program, Sources), String> {
    let mut l = Linker::default();
    l.visit(name.rsplit('/').next().unwrap_or(name), src, "", load)?;
    l.sources.files[0].1 = name.into();
    l.tokens.push((T::End, src.lines().count().max(1)));
    let mut prog =
        super::parse::tokens(l.tokens, &crate::builtins::find, &l.sources).map_err(|e| l.sources.render(e))?;
    for (key, path) in &l.sources.shaders {
        if let Some((scope, _)) = key.rsplit_once('.') {
            prog.shader_scopes.insert(path.clone(), format!("{scope}."));
        }
    }
    // An embedded helper can have the same name as another module's helper.
    // Keep nonlocal includes unchanged so existing shader libraries still work.
    let paths = l.sources.embedded.keys().cloned().collect::<HashSet<_>>();
    for (path, body) in &mut l.sources.embedded {
        if let Some(scope) = prog.shader_scopes.get(path) {
            let mut resolved = String::new();
            for line in body.lines() {
                if let Some(arg) = line.trim().strip_prefix("#include") {
                    let include = arg.trim().trim_matches(['"', '<', '>']);
                    if paths.contains(&format!("shaders/{scope}{include}")) {
                        resolved += &format!("#include \"{scope}{include}\"\n");
                        continue;
                    }
                }
                resolved += line;
                resolved.push('\n');
            }
            *body = resolved;
        }
    }
    prog.embedded = std::mem::take(&mut l.sources.embedded);
    super::glsl_types::expand(&mut prog)?;
    Ok((prog, l.sources))
}
