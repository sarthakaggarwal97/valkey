//! JSONPath subset evaluated directly on the parsed DOM:
//! `$`, `.a`, `['a']`, `[0]`, `[-1]`, `[*]`, `.*`, `..name`, plus legacy `.a.b` paths.
use simd_json::OwnedValue as V;

#[derive(Debug, Clone, PartialEq)]
pub enum Pk {
    K(String),
    I(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Seg {
    Child(String),
    Index(i64),
    Wild,
    Desc(Box<Seg>),
}

#[derive(Debug)]
pub struct Path {
    pub segs: Vec<Seg>,
    /// true for legacy (non-`$`) paths: replies are bare values, not arrays.
    pub legacy: bool,
}

pub fn parse(s: &str) -> Result<Path, String> {
    let legacy = !s.starts_with('$');
    let full = if !legacy {
        s.to_string()
    } else if s == "." {
        "$".to_string()
    } else if s.starts_with('.') {
        format!("${s}")
    } else {
        format!("$.{s}")
    };
    let b = full.as_bytes();
    let n = b.len();
    let mut i = 1;
    let mut segs = Vec::new();
    let bad = || format!("ERR Invalid path '{s}'");
    while i < n {
        let mut desc = false;
        let seg = match b[i] {
            b'.' => {
                if i + 1 < n && b[i + 1] == b'.' {
                    desc = true;
                    i += 2;
                } else {
                    i += 1;
                }
                if i >= n {
                    return Err(bad());
                }
                if b[i] == b'[' {
                    bracket(&full, &mut i).ok_or_else(bad)?
                } else if b[i] == b'*' {
                    i += 1;
                    Seg::Wild
                } else {
                    let st = i;
                    while i < n && b[i] != b'.' && b[i] != b'[' {
                        i += 1;
                    }
                    if st == i {
                        return Err(bad());
                    }
                    Seg::Child(full[st..i].to_string())
                }
            }
            b'[' => bracket(&full, &mut i).ok_or_else(bad)?,
            _ => return Err(bad()),
        };
        segs.push(if desc { Seg::Desc(Box::new(seg)) } else { seg });
    }
    Ok(Path { segs, legacy })
}

fn bracket(s: &str, i: &mut usize) -> Option<Seg> {
    let end = *i + s[*i..].find(']')?;
    let inner = s[*i + 1..end].trim();
    *i = end + 1;
    if inner == "*" {
        return Some(Seg::Wild);
    }
    let q = inner.as_bytes().first().copied()?;
    if (q == b'\'' || q == b'"') && inner.len() >= 2 && inner.ends_with(q as char) {
        return Some(Seg::Child(inner[1..inner.len() - 1].to_string()));
    }
    inner.parse::<i64>().ok().map(Seg::Index)
}

fn resolve(i: i64, len: usize) -> Option<usize> {
    let r = if i < 0 { len as i64 + i } else { i };
    (0..len as i64).contains(&r).then_some(r as usize)
}

/// Concrete paths of every node matching `segs` (document order).
pub fn select(root: &V, segs: &[Seg]) -> Vec<Vec<Pk>> {
    let mut out = Vec::new();
    walk(root, segs, &mut Vec::new(), &mut out);
    out
}

fn walk(node: &V, segs: &[Seg], path: &mut Vec<Pk>, out: &mut Vec<Vec<Pk>>) {
    let Some((s, rest)) = segs.split_first() else {
        out.push(path.clone());
        return;
    };
    if let Seg::Desc(inner) = s {
        apply(node, inner, rest, path, out);
        match node {
            V::Object(m) => {
                for (k, c) in m.iter() {
                    path.push(Pk::K(k.clone()));
                    walk(c, segs, path, out);
                    path.pop();
                }
            }
            V::Array(a) => {
                for (i, c) in a.iter().enumerate() {
                    path.push(Pk::I(i));
                    walk(c, segs, path, out);
                    path.pop();
                }
            }
            _ => {}
        }
    } else {
        apply(node, s, rest, path, out);
    }
}

fn apply(node: &V, s: &Seg, rest: &[Seg], path: &mut Vec<Pk>, out: &mut Vec<Vec<Pk>>) {
    match (s, node) {
        (Seg::Child(n), V::Object(m)) => {
            if let Some(c) = m.get(n.as_str()) {
                path.push(Pk::K(n.clone()));
                walk(c, rest, path, out);
                path.pop();
            }
        }
        (Seg::Index(i), V::Array(a)) => {
            if let Some(ix) = resolve(*i, a.len()) {
                path.push(Pk::I(ix));
                walk(&a[ix], rest, path, out);
                path.pop();
            }
        }
        (Seg::Wild, V::Object(m)) => {
            for (k, c) in m.iter() {
                path.push(Pk::K(k.clone()));
                walk(c, rest, path, out);
                path.pop();
            }
        }
        (Seg::Wild, V::Array(a)) => {
            for (i, c) in a.iter().enumerate() {
                path.push(Pk::I(i));
                walk(c, rest, path, out);
                path.pop();
            }
        }
        _ => {}
    }
}

pub fn get<'a>(root: &'a V, path: &[Pk]) -> Option<&'a V> {
    let mut cur = root;
    for p in path {
        cur = match (p, cur) {
            (Pk::K(k), V::Object(m)) => m.get(k.as_str())?,
            (Pk::I(i), V::Array(a)) => a.get(*i)?,
            _ => return None,
        };
    }
    Some(cur)
}

pub fn get_mut<'a>(root: &'a mut V, path: &[Pk]) -> Option<&'a mut V> {
    let mut cur = root;
    for p in path {
        cur = match (p, cur) {
            (Pk::K(k), V::Object(m)) => m.get_mut(k.as_str())?,
            (Pk::I(i), V::Array(a)) => a.get_mut(*i)?,
            _ => return None,
        };
    }
    Some(cur)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> V {
        let mut s = br#"{"a":{"b":[1,2,3],"name":"x"},"n":5,"l":[{"name":"p"},{"name":"q"}]}"#.to_vec();
        simd_json::to_owned_value(&mut s).unwrap()
    }
    fn sel(p: &str) -> Vec<String> {
        let d = doc();
        let p = parse(p).unwrap();
        select(&d, &p.segs)
            .iter()
            .map(|x| simd_json::to_string(get(&d, x).unwrap()).unwrap())
            .collect()
    }

    #[test]
    fn basics() {
        assert_eq!(sel("$"), vec![simd_json::to_string(&doc()).unwrap()]);
        assert_eq!(sel("$.a.b"), ["[1,2,3]"]);
        assert_eq!(sel("$.a.b[-1]"), ["3"]);
        assert_eq!(sel("$.a.b[*]"), ["1", "2", "3"]);
        assert_eq!(sel("$.l[*].name"), ["\"p\"", "\"q\""]);
        assert_eq!(sel("$..name"), ["\"x\"", "\"p\"", "\"q\""]);
        assert_eq!(sel("$['a']['b'][0]"), ["1"]);
        assert!(sel("$.zzz").is_empty());
        assert!(sel("$.a.b[9]").is_empty());
    }

    #[test]
    fn legacy() {
        let p = parse(".a.b[0]").unwrap();
        assert!(p.legacy);
        assert_eq!(parse("a.b[0]").unwrap().segs, p.segs);
        assert!(parse(".").unwrap().segs.is_empty());
        assert!(parse("$.").is_err());
    }
}
