use std::{collections::HashMap, sync::OnceLock};

// Built-in mappings exported with digraph_getlist(1) from Vim 9.1.1752
// started with -Nu NONE -i NONE.
static VIM_DIGRAPHS: OnceLock<HashMap<String, char>> = OnceLock::new();

fn lookup(first: char, second: char) -> char {
    let mappings = VIM_DIGRAPHS.get_or_init(|| {
        serde_json::from_str(include_str!("vim_digraphs.json")).expect("valid Vim digraph table")
    });
    mappings
        .get(&format!("{first}{second}"))
        .copied()
        .unwrap_or_else(|| {
            if first == ' ' {
                char::from_u32(second as u32 | 0x80).unwrap_or(second)
            } else {
                second
            }
        })
}

fn compose(first: char, second: char) -> char {
    let direct = lookup(first, second);
    if direct != second || first == second {
        return direct;
    }

    let reversed = lookup(second, first);
    if reversed != first { reversed } else { second }
}

#[derive(Default)]
pub enum Digraph {
    #[default]
    Inactive,
    First,
    Second(char),
}

impl Digraph {
    pub fn push(&mut self, key: char, input: &mut String) {
        *self = match *self {
            Self::Inactive => {
                input.push(key);
                Self::Inactive
            }
            Self::First => Self::Second(key),
            Self::Second(first) => {
                input.push(compose(first, key));
                Self::Inactive
            }
        };
    }

    pub fn pending(&self) -> Option<char> {
        match *self {
            Self::Inactive => None,
            Self::First => Some('?'),
            Self::Second(first) => Some(first),
        }
    }
}
