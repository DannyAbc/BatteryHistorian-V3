//! `historianutils.SubexpNames`（historianutils.go:62-74）手工复刻 + Go regexp
//! 元语言（regexp/syntax/doc.go:116-118）：`\d=[0-9]`、`\s=[\t\n\f\r ]`、
//! `\w=[0-9A-Za-z_]`；`*`/`+` 贪婪回溯、左先序（非 POSIX），不引 regex crate。
//! 匹配入口先整行 `trim`（Go `strings.TrimSpace`＝Unicode White_Space，Rust
//! `str::trim` 等价），命中后每个捕获值再 trim，未参与分组值为空串。
//! 简单叶子原子（Lit/Class/Any）的 `*`/`+`/`?` 重复以迭代收集贪心位置后逆序回溯实现，
//! 保持同一 longest-first 回溯与捕获顺序，同时避免超长行（如 MB 级单行的 `.*`）递归栈溢出。

type Slots = Vec<(usize, usize)>;
type Cont<'a> = &'a mut dyn FnMut(&mut Slots, usize) -> bool;

const NO_POS: usize = usize::MAX;

#[derive(Debug, Clone)]
enum ClassItem {
    Ch(char),
    Range(char, char),
    Digit,
    Space,
    Word,
}

#[derive(Debug, Clone)]
enum Node {
    Lit(char),
    Any,
    Class {
        negated: bool,
        items: Vec<ClassItem>,
    },
    Start,
    End,
    Group {
        slot: usize,
        alts: Vec<Vec<Node>>,
    },
    Repeat {
        node: Box<Node>,
        min: u32,
        max: u32,
    },
}

pub struct Regex {
    alts: Vec<Vec<Node>>,
    slots: usize,
    names: Vec<String>,
}

/// 命中捕获：slot 序存储（含空名组），`get` 取最后写入者（Go map 覆写语义）。
pub struct Captures {
    values: Vec<(String, String)>,
}

impl Captures {
    pub fn get(&self, name: &str) -> &str {
        self.values
            .iter()
            .rev()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
            .unwrap_or("")
    }
}

pub fn subexp_names(r: &Regex, s: &str) -> Option<Captures> {
    r.find(s.trim())
}

impl Regex {
    pub fn new(pattern: &str) -> Regex {
        let mut p = Parser {
            chars: pattern.chars().collect(),
            pos: 0,
            slot: 1,
            names: vec![String::new()],
        };
        let alts = p.parse_alternation();
        assert_eq!(p.pos, p.chars.len(), "正则未消费完: {pattern}");
        Regex {
            alts,
            slots: p.slot,
            names: p.names,
        }
    }

    pub fn is_match(&self, text: &str) -> bool {
        self.find(text).is_some()
    }

    pub fn find(&self, text: &str) -> Option<Captures> {
        let chars: Vec<char> = text.chars().collect();
        let mut slots: Slots = vec![(NO_POS, NO_POS); self.slots];
        for start in 0..=chars.len() {
            for s in slots.iter_mut() {
                *s = (NO_POS, NO_POS);
            }
            slots[0] = (start, start);
            let mut matched_end: Option<usize> = None;
            for alt in &self.alts {
                let mut k = |sl: &mut Slots, p: usize| -> bool {
                    sl[0] = (start, p);
                    matched_end = Some(p);
                    true
                };
                if m_seq(alt, &chars, start, &mut slots, &mut k) {
                    break;
                }
            }
            if matched_end.is_some() {
                let values = self
                    .names
                    .iter()
                    .enumerate()
                    .map(|(i, name)| {
                        let v = match slots[i] {
                            (s, e) if s != NO_POS && e != NO_POS => {
                                chars[s..e].iter().collect::<String>()
                            }
                            _ => String::new(),
                        };
                        (name.clone(), v.trim().to_string())
                    })
                    .collect();
                return Some(Captures { values });
            }
        }
        None
    }
}

fn class_matches(negated: bool, items: &[ClassItem], c: char) -> bool {
    let mut hit = items.iter().any(|it| match it {
        ClassItem::Ch(x) => c == *x,
        ClassItem::Range(a, b) => *a <= c && c <= *b,
        ClassItem::Digit => c.is_ascii_digit(),
        ClassItem::Space => matches!(c, ' ' | '\t' | '\n' | '\u{c}' | '\r'),
        ClassItem::Word => c.is_ascii_alphanumeric() || c == '_',
    });
    if negated {
        hit = !hit;
    }
    hit
}

struct RepCtx<'n, 't> {
    node: &'n Node,
    min: u32,
    max: u32,
    rest: &'n [Node],
    text: &'t [char],
}

fn m_seq(nodes: &[Node], text: &[char], pos: usize, slots: &mut Slots, k: Cont<'_>) -> bool {
    let Some((first, rest)) = nodes.split_first() else {
        return k(slots, pos);
    };
    match first {
        Node::Lit(c) => {
            if pos < text.len() && text[pos] == *c {
                return m_seq(rest, text, pos + 1, slots, k);
            }
            false
        }
        Node::Any => {
            if pos < text.len() && text[pos] != '\n' {
                return m_seq(rest, text, pos + 1, slots, k);
            }
            false
        }
        Node::Class { negated, items } => {
            if pos < text.len() && class_matches(*negated, items, text[pos]) {
                return m_seq(rest, text, pos + 1, slots, k);
            }
            false
        }
        Node::Start => {
            if pos == 0 {
                return m_seq(rest, text, pos, slots, k);
            }
            false
        }
        Node::End => {
            if pos == text.len() {
                return m_seq(rest, text, pos, slots, k);
            }
            false
        }
        Node::Group { slot, alts } => {
            let prev = slots[*slot];
            let mut ok = false;
            for alt in alts {
                slots[*slot] = (pos, NO_POS);
                let slot = *slot;
                let mut k2 = |sl: &mut Slots, p: usize| -> bool {
                    sl[slot] = (sl[slot].0, p);
                    m_seq(rest, text, p, sl, k)
                };
                if m_seq(alt, text, pos, slots, &mut k2) {
                    ok = true;
                    break;
                }
            }
            if !ok {
                slots[*slot] = prev;
            }
            ok
        }
        Node::Repeat { node, min, max } => {
            if matches!(node.as_ref(), Node::Lit(_) | Node::Class { .. } | Node::Any) {
                // 简单叶子原子每次恰消费 1 字符且不写捕获槽：迭代收集贪心位置后
                // 逆序尝试 rest，保持同一 longest-first 回溯序而不随行长递归。
                let mut positions = vec![pos];
                let mut cur = pos;
                while (positions.len() - 1) < (*max as usize) && cur < text.len() {
                    let c = text[cur];
                    let hit = match node.as_ref() {
                        Node::Lit(x) => *x == c,
                        Node::Class { negated, items } => class_matches(*negated, items, c),
                        Node::Any => c != '\n',
                        _ => false,
                    };
                    if !hit {
                        break;
                    }
                    cur += 1;
                    positions.push(cur);
                }
                for count in (*min as usize..positions.len()).rev() {
                    if m_seq(rest, text, positions[count], slots, k) {
                        return true;
                    }
                }
                return false;
            }
            let ctx = RepCtx {
                node,
                min: *min,
                max: *max,
                rest,
                text,
            };
            m_rep(&ctx, 0, pos, slots, k)
        }
    }
}

fn m_rep(ctx: &RepCtx<'_, '_>, count: u32, pos: usize, slots: &mut Slots, k: Cont<'_>) -> bool {
    if count < ctx.max {
        let one = std::slice::from_ref(ctx.node);
        let mut k2 = |sl: &mut Slots, p: usize| -> bool {
            if p == pos {
                // 空匹配不再递归（本批重复体均消费字符）。
                if count + 1 >= ctx.min {
                    return m_seq(ctx.rest, ctx.text, p, sl, k);
                }
                return false;
            }
            m_rep(ctx, count + 1, p, sl, k)
        };
        if m_seq(one, ctx.text, pos, slots, &mut k2) {
            return true;
        }
    }
    if count >= ctx.min {
        return m_seq(ctx.rest, ctx.text, pos, slots, k);
    }
    false
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    slot: usize,
    names: Vec<String>,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn parse_alternation(&mut self) -> Vec<Vec<Node>> {
        let mut alts = vec![self.parse_concat()];
        while self.peek() == Some('|') {
            self.pos += 1;
            alts.push(self.parse_concat());
        }
        alts
    }

    fn parse_concat(&mut self) -> Vec<Node> {
        let mut nodes = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            let atom = self.parse_atom();
            let (min, max) = match self.peek() {
                Some('*') => {
                    self.pos += 1;
                    (0, u32::MAX)
                }
                Some('+') => {
                    self.pos += 1;
                    (1, u32::MAX)
                }
                Some('?') => {
                    self.pos += 1;
                    (0, 1)
                }
                _ => (1, 1),
            };
            if min == 1 && max == 1 {
                nodes.push(atom);
            } else {
                nodes.push(Node::Repeat {
                    node: Box::new(atom),
                    min,
                    max,
                });
            }
        }
        nodes
    }

    fn parse_atom(&mut self) -> Node {
        let c = self.peek().expect("正则意外结束");
        self.pos += 1;
        match c {
            '(' => {
                if self.chars[self.pos..].starts_with(&['?', 'P', '<']) {
                    self.pos += 3;
                    let mut n = String::new();
                    while let Some(ch) = self.peek() {
                        self.pos += 1;
                        if ch == '>' {
                            break;
                        }
                        n.push(ch);
                    }
                    let slot = self.slot;
                    self.slot += 1;
                    self.names.push(n);
                    let alts = self.parse_alternation();
                    assert_eq!(self.peek(), Some(')'), "组未闭合");
                    self.pos += 1;
                    return Node::Group { slot, alts };
                }
                let slot = self.slot;
                self.slot += 1;
                self.names.push(String::new());
                let alts = self.parse_alternation();
                assert_eq!(self.peek(), Some(')'), "组未闭合");
                self.pos += 1;
                Node::Group { slot, alts }
            }
            '[' => self.parse_class(),
            '.' => Node::Any,
            '^' => Node::Start,
            '$' => Node::End,
            '\\' => {
                let e = self.peek().expect("转义意外结束");
                self.pos += 1;
                match e {
                    'd' => Node::Class {
                        negated: false,
                        items: vec![ClassItem::Digit],
                    },
                    'D' => Node::Class {
                        negated: true,
                        items: vec![ClassItem::Digit],
                    },
                    's' => Node::Class {
                        negated: false,
                        items: vec![ClassItem::Space],
                    },
                    'S' => Node::Class {
                        negated: true,
                        items: vec![ClassItem::Space],
                    },
                    'w' => Node::Class {
                        negated: false,
                        items: vec![ClassItem::Word],
                    },
                    'W' => Node::Class {
                        negated: true,
                        items: vec![ClassItem::Word],
                    },
                    other => Node::Lit(other),
                }
            }
            other => Node::Lit(other),
        }
    }

    fn parse_class_item(&mut self) -> ClassItem {
        let c = self.peek().expect("字符类意外结束");
        self.pos += 1;
        if c == '\\' {
            let e = self.peek().expect("字符类转义意外结束");
            self.pos += 1;
            return match e {
                'd' => ClassItem::Digit,
                's' => ClassItem::Space,
                'w' => ClassItem::Word,
                other => ClassItem::Ch(other),
            };
        }
        ClassItem::Ch(c)
    }

    fn parse_class(&mut self) -> Node {
        let negated = self.peek() == Some('^');
        if negated {
            self.pos += 1;
        }
        let mut items = Vec::new();
        loop {
            match self.peek() {
                None => panic!("字符类未闭合"),
                Some(']') => {
                    self.pos += 1;
                    break;
                }
                _ => {}
            }
            let item = self.parse_class_item();
            if self.peek() == Some('-')
                && self.chars.get(self.pos + 1).is_some_and(|c| *c != ']')
                && matches!(item, ClassItem::Ch(_))
            {
                let save = self.pos;
                self.pos += 1;
                let hi = self.parse_class_item();
                if let (ClassItem::Ch(lo), ClassItem::Ch(hi)) = (&item, &hi) {
                    items.push(ClassItem::Range(*lo, *hi));
                    continue;
                }
                // 区间端点非法（如 [\d-\s]）：`-` 按字面量处理，回退再解析。
                self.pos = save;
            }
            items.push(item);
        }
        Node::Class { negated, items }
    }
}
