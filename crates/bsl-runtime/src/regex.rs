//! Standard-library-only UTF-16 regular expression engine and runtime object
//! helpers for `РегулярноеВыражение`.

use crate::error::RuntimeError;
use crate::heap::{
    Heap, HeapObject, RegexGroupCollectionState, RegexGroupState, RegexMatchCollectionState,
    RegexMatchState, RegexPatternState, RegexSearchGroupState, RegexSearchResultState,
};
use crate::ops;
use crate::runtime::Runtime;
use crate::value::{ObjId, Value, ValueTag};

const MAX_NESTING_DEPTH: usize = 256;
const MAX_REPEAT_COPIES: usize = 10_000;
const MAX_PROGRAM_INSTRUCTIONS: usize = 100_000;
const MAX_ALTERNATION_BRANCHES: usize = 10_000;
const MAX_COMPILE_DEPTH: usize = 1_024;
const MAX_MATCH_STEPS: usize = 64_000_000;
const MATCH_STEPS_FLOOR: usize = 500_000;
const MATCH_STEPS_PER_UNIT: usize = 16;
const MAX_CHOICE_POINTS: usize = 1_000_000;
const MAX_UNDO_ENTRIES: usize = 1_000_000;

/// Compilation/matching options. Both flags default to `true` to mirror the
/// BSL object's default property values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegexFlags {
    pub ignore_case: bool,
    pub multiline: bool,
}

impl Default for RegexFlags {
    fn default() -> Self {
        Self {
            ignore_case: true,
            multiline: true,
        }
    }
}

/// One captured group with absolute 0-based UTF-16 offsets in the input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capture {
    pub name: String,
    pub units: Vec<u16>,
    pub start: usize,
    pub length: usize,
    /// False for a capture group that did not participate in this match.
    pub matched: bool,
}

/// A single match result (whole match plus capture groups, group 0 first).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegexMatch {
    pub units: Vec<u16>,
    pub start: usize,
    pub length: usize,
    pub groups: Vec<Capture>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Regex {
    program: Vec<Inst>,
    group_names: Vec<String>,
    loop_slots: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Inst {
    Char(u16),
    Any,
    Class(CharClass),
    Start,
    End,
    SaveStart(usize),
    SaveEnd(usize),
    SaveMark(usize),
    CheckProgress(usize),
    Split(usize, usize),
    Jump(usize),
    Match,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Expr {
    Empty,
    Char(u16),
    Any,
    Class(CharClass),
    Start,
    End,
    Group {
        capture: Option<usize>,
        expr: Box<Expr>,
    },
    Concat(Vec<Expr>),
    Alt(Vec<Expr>),
    Repeat {
        expr: Box<Expr>,
        min: usize,
        max: Option<usize>,
        greedy: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CharClass {
    negated: bool,
    items: Vec<ClassItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ClassItem {
    /// Inclusive source range plus its pre-folded endpoints (computed once at
    /// compile time so matching does not case-fold the bounds per character).
    Range(u16, u16, u16, u16),
    Digit,
    NotDigit,
    Space,
    NotSpace,
    Word,
    NotWord,
}

enum ClassAtom {
    Char(u16),
    Item(ClassItem),
}

impl CharClass {
    fn matches(&self, unit: u16, ignore_case: bool) -> bool {
        let matched = self
            .items
            .iter()
            .any(|item| item.matches(unit, ignore_case));
        if self.negated {
            !matched
        } else {
            matched
        }
    }
}

impl ClassItem {
    fn matches(&self, unit: u16, ignore_case: bool) -> bool {
        match self {
            ClassItem::Range(low, high, low_folded, high_folded) => {
                if unit >= *low && unit <= *high {
                    return true;
                }
                if ignore_case {
                    let folded = fold_unit(unit);
                    if folded >= *low && folded <= *high {
                        return true;
                    }
                    if low_folded <= high_folded
                        && folded >= *low_folded
                        && folded <= *high_folded
                    {
                        return true;
                    }
                }
                false
            }
            ClassItem::Digit => is_digit_unit_unicode(unit),
            ClassItem::NotDigit => !is_digit_unit_unicode(unit),
            ClassItem::Space => is_space_unit(unit),
            ClassItem::NotSpace => !is_space_unit(unit),
            ClassItem::Word => is_word_unit(unit),
            ClassItem::NotWord => !is_word_unit(unit),
        }
    }
}

struct Parser<'a> {
    units: &'a [u16],
    pos: usize,
    groups: Vec<Option<String>>,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn new(units: &'a [u16]) -> Self {
        Self {
            units,
            pos: 0,
            groups: Vec::new(),
            depth: 0,
        }
    }

    fn peek(&self) -> Option<u16> {
        self.units.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<u16> {
        let unit = self.peek()?;
        self.pos += 1;
        Some(unit)
    }

    fn expect(&mut self, expected: u16, detail: &str) -> Result<(), RuntimeError> {
        if self.peek() == Some(expected) {
            self.pos += 1;
            Ok(())
        } else {
            Err(pattern_error(detail))
        }
    }

    fn parse(&mut self) -> Result<Expr, RuntimeError> {
        let expr = self.parse_alternation()?;
        if self.pos < self.units.len() {
            if self.units[self.pos] == byte(b')') {
                return Err(pattern_error("лишняя закрывающая скобка"));
            }
            return Err(pattern_error("неожиданный символ"));
        }
        Ok(expr)
    }

    fn parse_alternation(&mut self) -> Result<Expr, RuntimeError> {
        let mut branches = vec![self.parse_sequence()?];
        while self.peek() == Some(byte(b'|')) {
            self.pos += 1;
            branches.push(self.parse_sequence()?);
        }
        if branches.len() == 1 {
            Ok(branches.pop().unwrap_or(Expr::Empty))
        } else {
            Ok(Expr::Alt(branches))
        }
    }

    fn parse_sequence(&mut self) -> Result<Expr, RuntimeError> {
        let mut items = Vec::new();
        while let Some(unit) = self.peek() {
            if unit == byte(b'|') || unit == byte(b')') {
                break;
            }
            let atom = self.parse_atom()?;
            items.push(self.parse_quantifier(atom)?);
        }
        if items.is_empty() {
            Ok(Expr::Empty)
        } else if items.len() == 1 {
            Ok(items.pop().unwrap_or(Expr::Empty))
        } else {
            Ok(Expr::Concat(items))
        }
    }

    fn parse_atom(&mut self) -> Result<Expr, RuntimeError> {
        let Some(unit) = self.bump() else {
            return Err(pattern_error("неожиданный конец шаблона"));
        };
        if unit == byte(b'(') {
            return self.parse_group();
        }
        if unit == byte(b'[') {
            return self.parse_class();
        }
        if unit == byte(b'.') {
            return Ok(Expr::Any);
        }
        if unit == byte(b'^') {
            return Ok(Expr::Start);
        }
        if unit == byte(b'$') {
            return Ok(Expr::End);
        }
        if unit == byte(b'\\') {
            return self.parse_escape();
        }
        if unit == byte(b'*') || unit == byte(b'+') || unit == byte(b'?') {
            return Err(pattern_error("квантификатор без предшествующего выражения"));
        }
        if unit == byte(b'{')
            && self
                .units
                .get(self.pos)
                .copied()
                .map(is_digit_unit)
                .unwrap_or(false)
        {
            return Err(pattern_error("квантификатор без предшествующего выражения"));
        }
        Ok(Expr::Char(unit))
    }

    fn parse_group(&mut self) -> Result<Expr, RuntimeError> {
        if self.depth >= MAX_NESTING_DEPTH {
            return Err(pattern_error("слишком глубокая вложенность групп"));
        }
        self.depth += 1;
        let result = self.parse_group_inner();
        self.depth -= 1;
        result
    }

    fn parse_group_inner(&mut self) -> Result<Expr, RuntimeError> {
        if self.peek() == Some(byte(b'?')) {
            self.pos += 1;
            match self.bump() {
                Some(unit) if unit == byte(b':') => {
                    let inner = self.parse_alternation()?;
                    self.expect(byte(b')'), "незавершённая группа")?;
                    Ok(Expr::Group {
                        capture: None,
                        expr: Box::new(inner),
                    })
                }
                Some(unit) if unit == byte(b'<') => {
                    let name = self.parse_group_name()?;
                    let id = self.groups.len();
                    self.groups.push(Some(name));
                    let inner = self.parse_alternation()?;
                    self.expect(byte(b')'), "незавершённая группа")?;
                    Ok(Expr::Group {
                        capture: Some(id),
                        expr: Box::new(inner),
                    })
                }
                Some(_) => Err(pattern_error("неподдерживаемая конструкция группы")),
                None => Err(pattern_error("незавершённая группа")),
            }
        } else {
            let id = self.groups.len();
            self.groups.push(None);
            let inner = self.parse_alternation()?;
            self.expect(byte(b')'), "незавершённая группа")?;
            Ok(Expr::Group {
                capture: Some(id),
                expr: Box::new(inner),
            })
        }
    }

    fn parse_group_name(&mut self) -> Result<String, RuntimeError> {
        let start = self.pos;
        while let Some(unit) = self.peek() {
            if unit == byte(b'>') {
                break;
            }
            self.pos += 1;
        }
        if self.peek() != Some(byte(b'>')) {
            return Err(pattern_error("незавершённое имя группы"));
        }
        let name_units = &self.units[start..self.pos];
        if name_units.is_empty() {
            return Err(pattern_error("пустое имя группы"));
        }
        if is_digit_unit(name_units[0]) || !name_units.iter().all(|&unit| is_word_unit(unit)) {
            return Err(pattern_error("недопустимое имя группы"));
        }
        let name = String::from_utf16_lossy(name_units);
        self.pos += 1;
        Ok(name)
    }

    fn parse_escape(&mut self) -> Result<Expr, RuntimeError> {
        let Some(unit) = self.bump() else {
            return Err(pattern_error("незавершённая escape-последовательность"));
        };
        if let Some(item) = class_item_for_escape(unit) {
            return Ok(Expr::Class(CharClass {
                negated: false,
                items: vec![item],
            }));
        }
        let literal = match unit {
            value if value == byte(b'n') => 0x0A,
            value if value == byte(b'r') => 0x0D,
            value if value == byte(b't') => 0x09,
            value if value == byte(b'f') => 0x0C,
            value if value == byte(b'v') => 0x0B,
            value if is_ascii_alphanumeric(value) => {
                return Err(pattern_error(format!(
                    "неизвестная escape-последовательность \\{}",
                    char::from_u32(value as u32).unwrap_or('?')
                )))
            }
            value => value,
        };
        Ok(Expr::Char(literal))
    }

    fn parse_class(&mut self) -> Result<Expr, RuntimeError> {
        let negated = if self.peek() == Some(byte(b'^')) {
            self.pos += 1;
            true
        } else {
            false
        };
        let mut items = Vec::new();
        let mut first = true;
        loop {
            let Some(unit) = self.peek() else {
                return Err(pattern_error("незавершённый класс символов"));
            };
            if unit == byte(b']') && !first {
                self.pos += 1;
                break;
            }
            first = false;
            let atom = self.parse_class_atom()?;
            let low = match atom {
                ClassAtom::Char(low) => low,
                ClassAtom::Item(item) => {
                    items.push(item);
                    continue;
                }
            };
            let has_range = self.peek() == Some(byte(b'-'))
                && self
                    .units
                    .get(self.pos + 1)
                    .copied()
                    .map(|next| next != byte(b']'))
                    .unwrap_or(false);
            if has_range {
                self.pos += 1;
                match self.parse_class_atom()? {
                    ClassAtom::Char(high) => {
                        if low > high {
                            return Err(pattern_error("неверный диапазон в классе символов"));
                        }
                        items.push(ClassItem::Range(
                            low,
                            high,
                            fold_unit(low),
                            fold_unit(high),
                        ));
                    }
                    ClassAtom::Item(_) => {
                        return Err(pattern_error("недопустимый диапазон в классе символов"));
                    }
                }
            } else {
                items.push(ClassItem::Range(low, low, fold_unit(low), fold_unit(low)));
            }
        }
        if items.is_empty() {
            return Err(pattern_error("пустой класс символов"));
        }
        Ok(Expr::Class(CharClass { negated, items }))
    }

    fn parse_class_atom(&mut self) -> Result<ClassAtom, RuntimeError> {
        let Some(unit) = self.bump() else {
            return Err(pattern_error("незавершённый класс символов"));
        };
        if unit != byte(b'\\') {
            return Ok(ClassAtom::Char(unit));
        }
        let Some(escape) = self.bump() else {
            return Err(pattern_error("незавершённая escape-последовательность"));
        };
        if let Some(item) = class_item_for_escape(escape) {
            return Ok(ClassAtom::Item(item));
        }
        let literal = match escape {
            value if value == byte(b'n') => 0x0A,
            value if value == byte(b'r') => 0x0D,
            value if value == byte(b't') => 0x09,
            value if value == byte(b'f') => 0x0C,
            value if value == byte(b'v') => 0x0B,
            value if is_ascii_alphanumeric(value) => {
                return Err(pattern_error(format!(
                    "неизвестная escape-последовательность в классе символов \\{}",
                    char::from_u32(value as u32).unwrap_or('?')
                )))
            }
            value => value,
        };
        Ok(ClassAtom::Char(literal))
    }

    fn parse_quantifier(&mut self, atom: Expr) -> Result<Expr, RuntimeError> {
        let (min, max, has_quantifier) = match self.peek() {
            Some(unit) if unit == byte(b'*') => {
                self.pos += 1;
                (0usize, None, true)
            }
            Some(unit) if unit == byte(b'+') => {
                self.pos += 1;
                (1usize, None, true)
            }
            Some(unit) if unit == byte(b'?') => {
                self.pos += 1;
                (0usize, Some(1usize), true)
            }
            Some(unit)
                if unit == byte(b'{')
                    && self
                        .units
                        .get(self.pos + 1)
                        .copied()
                        .map(is_digit_unit)
                        .unwrap_or(false) =>
            {
                let (min, max) = self.parse_braced_quantifier()?;
                (min, max, true)
            }
            _ => (0usize, Some(1usize), false),
        };
        if !has_quantifier {
            return Ok(atom);
        }
        if matches!(&atom, Expr::Start | Expr::End) {
            return Err(pattern_error("квантификатор после якоря"));
        }
        let greedy = if self.peek() == Some(byte(b'?')) {
            self.pos += 1;
            false
        } else {
            true
        };
        if self.quantifier_starts_here() {
            return Err(pattern_error("повторный квантификатор"));
        }
        Ok(Expr::Repeat {
            expr: Box::new(atom),
            min,
            max,
            greedy,
        })
    }

    fn quantifier_starts_here(&self) -> bool {
        match self.peek() {
            Some(unit) if unit == byte(b'*') || unit == byte(b'+') || unit == byte(b'?') => true,
            Some(unit) if unit == byte(b'{') => self
                .units
                .get(self.pos + 1)
                .copied()
                .map(is_digit_unit)
                .unwrap_or(false),
            _ => false,
        }
    }

    fn parse_braced_quantifier(&mut self) -> Result<(usize, Option<usize>), RuntimeError> {
        self.pos += 1; // '{'
        let min = self.parse_quantifier_number()?;
        if self.peek() == Some(byte(b'}')) {
            self.pos += 1;
            return Ok((min, Some(min)));
        }
        if self.peek() != Some(byte(b',')) {
            return Err(pattern_error("незавершённый квантификатор"));
        }
        self.pos += 1;
        match self.peek() {
            Some(unit) if unit == byte(b'}') => {
                self.pos += 1;
                Ok((min, None))
            }
            Some(unit) if is_digit_unit(unit) => {
                let max = self.parse_quantifier_number()?;
                if max < min {
                    return Err(pattern_error("неверный диапазон квантификатора"));
                }
                self.expect(byte(b'}'), "незавершённый квантификатор")?;
                Ok((min, Some(max)))
            }
            _ => Err(pattern_error("неверный квантификатор")),
        }
    }

    fn parse_quantifier_number(&mut self) -> Result<usize, RuntimeError> {
        let mut value = 0usize;
        let mut digits = 0usize;
        while let Some(unit) = self.peek() {
            if !is_digit_unit(unit) {
                break;
            }
            digits += 1;
            value = value
                .checked_mul(10)
                .and_then(|value| {
                    value.checked_add((unit - byte(b'0')) as usize)
                })
                .ok_or_else(|| pattern_error("слишком большое значение квантификатора"))?;
            if value > MAX_REPEAT_COPIES {
                return Err(pattern_error("слишком большое значение квантификатора"));
            }
            self.pos += 1;
        }
        if digits == 0 {
            return Err(pattern_error("неверный квантификатор"));
        }
        Ok(value)
    }
}

struct Compiler {
    insts: Vec<Inst>,
    loop_slots: usize,
    depth: usize,
}

impl Compiler {
    fn new() -> Self {
        Self {
            insts: Vec::new(),
            loop_slots: 0,
            depth: 0,
        }
    }

    fn emit(&mut self, inst: Inst) -> Result<usize, RuntimeError> {
        if self.insts.len() >= MAX_PROGRAM_INSTRUCTIONS {
            return Err(pattern_error(
                "слишком большой размер регулярного выражения",
            ));
        }
        self.insts.push(inst);
        Ok(self.insts.len() - 1)
    }

    fn compile_expr(
        &mut self,
        expr: &Expr,
        mapping: &[usize],
    ) -> Result<(), RuntimeError> {
        if self.depth >= MAX_COMPILE_DEPTH {
            return Err(pattern_error("слишком глубокая вложенность выражения"));
        }
        self.depth += 1;
        let result = self.compile_expr_inner(expr, mapping);
        self.depth -= 1;
        result
    }

    fn compile_expr_inner(
        &mut self,
        expr: &Expr,
        mapping: &[usize],
    ) -> Result<(), RuntimeError> {
        match expr {
            Expr::Empty => {}
            Expr::Char(unit) => {
                self.emit(Inst::Char(*unit))?;
            }
            Expr::Any => {
                self.emit(Inst::Any)?;
            }
            Expr::Class(class) => {
                self.emit(Inst::Class(class.clone()))?;
            }
            Expr::Start => {
                self.emit(Inst::Start)?;
            }
            Expr::End => {
                self.emit(Inst::End)?;
            }
            Expr::Group { capture, expr } => {
                if let Some(internal) = capture {
                    let index = mapping.get(*internal).copied().unwrap_or(0);
                    self.emit(Inst::SaveStart(index))?;
                    self.compile_expr(expr, mapping)?;
                    self.emit(Inst::SaveEnd(index))?;
                } else {
                    self.compile_expr(expr, mapping)?;
                }
            }
            Expr::Concat(items) => {
                for item in items {
                    self.compile_expr(item, mapping)?;
                }
            }
            Expr::Alt(branches) => {
                self.compile_alt(branches, mapping)?;
            }
            Expr::Repeat {
                expr,
                min,
                max,
                greedy,
            } => {
                for _ in 0..*min {
                    self.compile_expr(expr, mapping)?;
                }
                match max {
                    None => self.compile_star(expr, *greedy, mapping)?,
                    Some(max) => {
                        if *max > *min {
                            for _ in *min..*max {
                                self.compile_optional(expr, *greedy, mapping)?;
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn compile_alt(
        &mut self,
        branches: &[Expr],
        mapping: &[usize],
    ) -> Result<(), RuntimeError> {
        if branches.is_empty() {
            return Ok(());
        }
        if branches.len() > MAX_ALTERNATION_BRANCHES {
            return Err(pattern_error(
                "слишком много альтернатив в регулярном выражении",
            ));
        }
        if branches.len() == 1 {
            return self.compile_expr(&branches[0], mapping);
        }
        let mut splits: Vec<(usize, usize, usize)> = Vec::with_capacity(branches.len() - 1);
        let mut last_branch_start = 0usize;
        for (index, branch) in branches.iter().enumerate() {
            if index + 1 < branches.len() {
                let split_pos = self.emit(Inst::Split(0, 0))?;
                let branch_start = self.insts.len();
                self.compile_expr(branch, mapping)?;
                let jump_pos = self.emit(Inst::Jump(0))?;
                splits.push((split_pos, branch_start, jump_pos));
            } else {
                last_branch_start = self.insts.len();
                self.compile_expr(branch, mapping)?;
            }
        }
        let end = self.insts.len();
        let split_count = splits.len();
        for (index, &(split_pos, branch_start, jump_pos)) in splits.iter().enumerate() {
            let second = if index + 1 < split_count {
                splits[index + 1].0
            } else {
                last_branch_start
            };
            self.insts[split_pos] = Inst::Split(branch_start, second);
            self.insts[jump_pos] = Inst::Jump(end);
        }
        Ok(())
    }

    fn compile_star(
        &mut self,
        expr: &Expr,
        greedy: bool,
        mapping: &[usize],
    ) -> Result<(), RuntimeError> {
        let slot = self.loop_slots;
        self.loop_slots += 1;
        let split = self.emit(Inst::Split(0, 0))?;
        let body = self.insts.len();
        self.emit(Inst::SaveMark(slot))?;
        self.compile_expr(expr, mapping)?;
        self.emit(Inst::CheckProgress(slot))?;
        self.emit(Inst::Jump(split))?;
        let after = self.insts.len();
        self.insts[split] = if greedy {
            Inst::Split(body, after)
        } else {
            Inst::Split(after, body)
        };
        Ok(())
    }

    fn compile_optional(
        &mut self,
        expr: &Expr,
        greedy: bool,
        mapping: &[usize],
    ) -> Result<(), RuntimeError> {
        let split = self.emit(Inst::Split(0, 0))?;
        let body = self.insts.len();
        self.compile_expr(expr, mapping)?;
        let after = self.insts.len();
        self.insts[split] = if greedy {
            Inst::Split(body, after)
        } else {
            Inst::Split(after, body)
        };
        Ok(())
    }
}

impl Regex {
    pub fn compile(pattern: &str) -> Result<Self, RuntimeError> {
        Self::compile_utf16(&crate::encode_utf16(pattern))
    }

    pub fn compile_utf16(pattern: &[u16]) -> Result<Self, RuntimeError> {
        let mut parser = Parser::new(pattern);
        let ast = parser.parse()?;
        let groups = parser.groups;
        let mut mapping = vec![0usize; groups.len()];
        let mut group_names = vec![String::new(); groups.len() + 1];
        group_names[0] = "0".to_string();
        let mut next = 1usize;
        for (internal, name) in groups.iter().enumerate() {
            if name.is_none() {
                mapping[internal] = next;
                group_names[next] = next.to_string();
                next += 1;
            }
        }
        for (internal, name) in groups.iter().enumerate() {
            if let Some(name) = name {
                mapping[internal] = next;
                group_names[next] = name.clone();
                next += 1;
            }
        }
        let mut compiler = Compiler::new();
        compiler.compile_expr(&ast, &mapping)?;
        compiler.emit(Inst::Match)?;
        let loop_slots = compiler.loop_slots;
        Ok(Self {
            program: compiler.insts,
            group_names,
            loop_slots,
        })
    }

    pub fn find(
        &self,
        input: &[u16],
        flags: RegexFlags,
    ) -> Result<Option<RegexMatch>, RuntimeError> {
        self.find_from(input, 0, flags)
    }

    pub fn find_from(
        &self,
        input: &[u16],
        from: usize,
        flags: RegexFlags,
    ) -> Result<Option<RegexMatch>, RuntimeError> {
        let mut budget = MatchBudget::new(input);
        self.find_from_with_budget(input, from, flags, &mut budget)
    }

    fn find_from_with_budget(
        &self,
        input: &[u16],
        from: usize,
        flags: RegexFlags,
        budget: &mut MatchBudget,
    ) -> Result<Option<RegexMatch>, RuntimeError> {
        let mut scratch = MatchScratch::new(self.group_names.len(), self.loop_slots);
        self.find_from_with_scratch(input, from, flags, budget, &mut scratch, true)
    }

    /// Scans candidate start positions using precomputed literal-prefix and
    /// anchor hints, reusing the match scratch buffers across attempts.
    fn find_from_with_scratch(
        &self,
        input: &[u16],
        from: usize,
        flags: RegexFlags,
        budget: &mut MatchBudget,
        scratch: &mut MatchScratch,
        need_capture: bool,
    ) -> Result<Option<RegexMatch>, RuntimeError> {
        if from > input.len() {
            return Ok(None);
        }
        let hints = self.search_hints(flags);
        if hints.anchored && from > 0 {
            return Ok(None);
        }
        let last_start = if hints.anchored { 0 } else { input.len() };
        for start in from..=last_start {
            if let Some(expected) = hints.first_unit {
                if start >= input.len()
                    || !units_equal(input[start], expected, flags.ignore_case)
                {
                    continue;
                }
            }
            if let Some(found) =
                self.match_at(input, start, flags, budget, scratch, need_capture, false)?
            {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    fn search_hints(&self, flags: RegexFlags) -> SearchHints {
        for instruction in &self.program {
            match instruction {
                Inst::SaveStart(_) | Inst::SaveEnd(_) | Inst::SaveMark(_) => continue,
                Inst::Char(unit) => {
                    return SearchHints {
                        first_unit: Some(*unit),
                        anchored: false,
                    }
                }
                Inst::Start => {
                    return SearchHints {
                        first_unit: None,
                        anchored: !flags.multiline,
                    }
                }
                _ => break,
            }
        }
        SearchHints {
            first_unit: None,
            anchored: false,
        }
    }

    pub fn is_match(&self, input: &[u16], flags: RegexFlags) -> Result<bool, RuntimeError> {
        let mut budget = MatchBudget::new(input);
        let mut scratch = MatchScratch::new(self.group_names.len(), self.loop_slots);
        Ok(self
            .find_from_with_scratch(input, 0, flags, &mut budget, &mut scratch, false)?
            .is_some())
    }

    /// Matches the whole input from position 0 to its end (1C full-string
    /// regex matching used by `СтрПодобнаПоРегулярномуВыражению`).
    pub fn is_full_match(&self, input: &[u16], flags: RegexFlags) -> Result<bool, RuntimeError> {
        let mut budget = MatchBudget::new(input);
        let mut scratch = MatchScratch::new(self.group_names.len(), self.loop_slots);
        Ok(self
            .match_at(input, 0, flags, &mut budget, &mut scratch, false, true)?
            .is_some())
    }

    /// Finds the `nth` (1-based) non-overlapping match starting at or after
    /// `from`, sharing one match budget across earlier attempts.
    pub fn find_nth_from(
        &self,
        input: &[u16],
        from: usize,
        nth: usize,
        flags: RegexFlags,
    ) -> Result<Option<RegexMatch>, RuntimeError> {
        if nth == 0 {
            return Ok(None);
        }
        let mut budget = MatchBudget::new(input);
        let mut scratch = MatchScratch::new(self.group_names.len(), self.loop_slots);
        let mut search_from = from;
        let mut remaining = nth;
        loop {
            if search_from > input.len() {
                return Ok(None);
            }
            let Some(found) = self.find_from_with_scratch(
                input,
                search_from,
                flags,
                &mut budget,
                &mut scratch,
                remaining == 1,
            )?
            else {
                return Ok(None);
            };
            let end = found.start + found.length;
            let empty = found.length == 0;
            if remaining == 1 {
                return Ok(Some(found));
            }
            remaining -= 1;
            if empty {
                if end >= input.len() {
                    return Ok(None);
                }
                search_from = end + 1;
            } else {
                search_from = end;
            }
        }
    }

    pub fn find_all(
        &self,
        input: &[u16],
        flags: RegexFlags,
    ) -> Result<Vec<RegexMatch>, RuntimeError> {
        let mut budget = MatchBudget::new(input);
        let mut scratch = MatchScratch::new(self.group_names.len(), self.loop_slots);
        let mut matches = Vec::new();
        let mut search_from = 0usize;
        loop {
            if search_from > input.len() {
                break;
            }
            let Some(found) = self.find_from_with_scratch(
                input,
                search_from,
                flags,
                &mut budget,
                &mut scratch,
                true,
            )?
            else {
                break;
            };
            let end = found.start + found.length;
            let empty = found.length == 0;
            matches.push(found);
            if empty {
                if end >= input.len() {
                    break;
                }
                search_from = end + 1;
            } else {
                search_from = end;
            }
        }
        Ok(matches)
    }

    /// Streams matches one at a time with the same budget and empty-match
    /// advancement rules as `find_all`, without materializing all matches.
    fn for_each_match<F>(
        &self,
        input: &[u16],
        flags: RegexFlags,
        need_capture: bool,
        mut visit: F,
    ) -> Result<(), RuntimeError>
    where
        F: FnMut(&RegexMatch) -> Result<(), RuntimeError>,
    {
        let mut budget = MatchBudget::new(input);
        let mut scratch = MatchScratch::new(self.group_names.len(), self.loop_slots);
        let mut search_from = 0usize;
        loop {
            if search_from > input.len() {
                break;
            }
            let Some(found) = self.find_from_with_scratch(
                input,
                search_from,
                flags,
                &mut budget,
                &mut scratch,
                need_capture,
            )?
            else {
                break;
            };
            let end = found.start + found.length;
            let empty = found.length == 0;
            visit(&found)?;
            if empty {
                if end >= input.len() {
                    break;
                }
                search_from = end + 1;
            } else {
                search_from = end;
            }
        }
        Ok(())
    }

    pub fn split(
        &self,
        input: &[u16],
        flags: RegexFlags,
    ) -> Result<Vec<Vec<u16>>, RuntimeError> {
        let mut parts = Vec::new();
        let mut last = 0usize;
        self.for_each_match(input, flags, false, |found| {
            let start = found.start.min(input.len());
            let end = (found.start + found.length).min(input.len());
            if start < last {
                return Ok(());
            }
            parts.push(input[last..start].to_vec());
            last = end;
            Ok(())
        })?;
        parts.push(input[last..].to_vec());
        Ok(parts)
    }

    pub fn replace_all(
        &self,
        input: &[u16],
        replacement: &[u16],
        flags: RegexFlags,
    ) -> Result<Vec<u16>, RuntimeError> {
        let needs_groups = replacement.contains(&byte(b'$'));
        let mut output = Vec::with_capacity(input.len());
        let mut last = 0usize;
        self.for_each_match(input, flags, needs_groups, |found| {
            let start = found.start.min(input.len());
            let end = (found.start + found.length).min(input.len());
            if start < last {
                return Ok(());
            }
            output.extend_from_slice(&input[last..start]);
            if needs_groups {
                expand_replacement(replacement, found, &mut output);
            } else {
                output.extend_from_slice(replacement);
            }
            last = end;
            Ok(())
        })?;
        output.extend_from_slice(&input[last..]);
        Ok(output)
    }

    fn match_at(
        &self,
        input: &[u16],
        start: usize,
        flags: RegexFlags,
        budget: &mut MatchBudget,
        scratch: &mut MatchScratch,
        need_capture: bool,
        require_end: bool,
    ) -> Result<Option<RegexMatch>, RuntimeError> {
        let group_count = self.group_names.len();
        scratch.reset();
        let MatchScratch {
            caps,
            marks,
            undo,
            choices,
        } = scratch;
        let mut pc = 0usize;
        let mut pos = start;
        loop {
            budget.consume_step()?;
            let mut failed = false;
            match &self.program[pc] {
                Inst::Char(expected) => {
                    if pos < input.len() && units_equal(input[pos], *expected, flags.ignore_case)
                    {
                        pos += 1;
                        pc += 1;
                    } else {
                        failed = true;
                    }
                }
                Inst::Any => {
                    if pos < input.len() && input[pos] != 0x0A {
                        pos += 1;
                        pc += 1;
                    } else {
                        failed = true;
                    }
                }
                Inst::Class(class) => {
                    if pos < input.len() && class.matches(input[pos], flags.ignore_case) {
                        pos += 1;
                        pc += 1;
                    } else {
                        failed = true;
                    }
                }
                Inst::Start => {
                    let at_start = pos == 0
                        || (flags.multiline && pos > 0 && input[pos - 1] == 0x0A);
                    if at_start {
                        pc += 1;
                    } else {
                        failed = true;
                    }
                }
                Inst::End => {
                    let at_end = pos == input.len();
                    let before_newline = pos < input.len()
                        && input[pos] == 0x0A
                        && (flags.multiline || pos + 1 == input.len());
                    if at_end || before_newline {
                        pc += 1;
                    } else {
                        failed = true;
                    }
                }
                Inst::SaveStart(group) => {
                    let previous = caps[*group].0;
                    if previous != pos {
                        budget.consume_undo()?;
                        undo.push(Undo::CaptureStart {
                            group: *group,
                            previous,
                        });
                        caps[*group].0 = pos;
                    }
                    pc += 1;
                }
                Inst::SaveEnd(group) => {
                    let previous = caps[*group].1;
                    if previous != pos {
                        budget.consume_undo()?;
                        undo.push(Undo::CaptureEnd {
                            group: *group,
                            previous,
                        });
                        caps[*group].1 = pos;
                    }
                    pc += 1;
                }
                Inst::SaveMark(slot) => {
                    let previous = marks[*slot];
                    if previous != pos {
                        budget.consume_undo()?;
                        undo.push(Undo::Mark {
                            slot: *slot,
                            previous,
                        });
                        marks[*slot] = pos;
                    }
                    pc += 1;
                }
                Inst::CheckProgress(slot) => {
                    if pos == marks[*slot] {
                        failed = true;
                    } else {
                        pc += 1;
                    }
                }
                Inst::Split(first, second) => {
                    budget.consume_choice()?;
                    choices.push(Choice {
                        pc: *second,
                        pos,
                        undo_len: undo.len(),
                    });
                    pc = *first;
                }
                Inst::Jump(target) => {
                    pc = *target;
                }
                Inst::Match => {
                    if require_end && pos != input.len() {
                        failed = true;
                    } else if !need_capture {
                        return Ok(Some(RegexMatch {
                            units: Vec::new(),
                            start,
                            length: pos - start,
                            groups: Vec::new(),
                        }));
                    } else {
                        let mut groups = Vec::with_capacity(group_count);
                        for (index, name) in self.group_names.iter().enumerate() {
                            let (group_start, group_end) = if index == 0 {
                                (start, pos)
                            } else {
                                caps[index]
                            };
                            let matched = group_start != usize::MAX
                                && group_end != usize::MAX
                                && group_end >= group_start;
                            let (absolute_start, length) = if matched {
                                (group_start, group_end - group_start)
                            } else {
                                (0usize, 0usize)
                            };
                            let units = if length == 0 {
                                Vec::new()
                            } else {
                                input[absolute_start..absolute_start + length].to_vec()
                            };
                            groups.push(Capture {
                                name: name.clone(),
                                units,
                                start: absolute_start,
                                length,
                                matched,
                            });
                        }
                        return Ok(Some(RegexMatch {
                            units: input[start..pos].to_vec(),
                            start,
                            length: pos - start,
                            groups,
                        }));
                    }
                }
            }
            if failed {
                match choices.pop() {
                    Some(choice) => {
                        rollback_undo(undo, choice.undo_len, caps, marks);
                        pc = choice.pc;
                        pos = choice.pos;
                    }
                    None => return Ok(None),
                }
            }
        }
    }
}

struct SearchHints {
    first_unit: Option<u16>,
    anchored: bool,
}

struct MatchScratch {
    caps: Vec<(usize, usize)>,
    marks: Vec<usize>,
    undo: Vec<Undo>,
    choices: Vec<Choice>,
}

impl MatchScratch {
    fn new(group_count: usize, loop_slots: usize) -> Self {
        Self {
            caps: vec![(usize::MAX, usize::MAX); group_count],
            marks: vec![usize::MAX; loop_slots],
            undo: Vec::new(),
            choices: Vec::new(),
        }
    }

    fn reset(&mut self) {
        self.caps.fill((usize::MAX, usize::MAX));
        self.marks.fill(usize::MAX);
        self.undo.clear();
        self.choices.clear();
    }
}

struct MatchBudget {
    steps_remaining: usize,
    choices_remaining: usize,
    undo_remaining: usize,
}

impl MatchBudget {
    fn new(input: &[u16]) -> Self {
        let scaled = input
            .len()
            .saturating_mul(MATCH_STEPS_PER_UNIT)
            .saturating_add(MATCH_STEPS_FLOOR);
        Self {
            steps_remaining: scaled.min(MAX_MATCH_STEPS),
            choices_remaining: MAX_CHOICE_POINTS,
            undo_remaining: MAX_UNDO_ENTRIES,
        }
    }

    fn consume_step(&mut self) -> Result<(), RuntimeError> {
        if self.steps_remaining == 0 {
            return Err(complex_regex_error());
        }
        self.steps_remaining -= 1;
        Ok(())
    }

    fn consume_choice(&mut self) -> Result<(), RuntimeError> {
        if self.choices_remaining == 0 {
            return Err(complex_regex_error());
        }
        self.choices_remaining -= 1;
        Ok(())
    }

    fn consume_undo(&mut self) -> Result<(), RuntimeError> {
        if self.undo_remaining == 0 {
            return Err(complex_regex_error());
        }
        self.undo_remaining -= 1;
        Ok(())
    }
}

struct Choice {
    pc: usize,
    pos: usize,
    undo_len: usize,
}

enum Undo {
    CaptureStart { group: usize, previous: usize },
    CaptureEnd { group: usize, previous: usize },
    Mark { slot: usize, previous: usize },
}

fn rollback_undo(
    undo: &mut Vec<Undo>,
    target_len: usize,
    caps: &mut [(usize, usize)],
    marks: &mut [usize],
) {
    while undo.len() > target_len {
        if let Some(entry) = undo.pop() {
            match entry {
                Undo::CaptureStart { group, previous } => caps[group].0 = previous,
                Undo::CaptureEnd { group, previous } => caps[group].1 = previous,
                Undo::Mark { slot, previous } => marks[slot] = previous,
            }
        }
    }
}

fn complex_regex_error() -> RuntimeError {
    RuntimeError::Bsl("Слишком сложное регулярное выражение".to_string())
}

fn expand_replacement(replacement: &[u16], matched: &RegexMatch, output: &mut Vec<u16>) {
    let mut index = 0usize;
    while index < replacement.len() {
        let unit = replacement[index];
        if unit != byte(b'$') {
            output.push(unit);
            index += 1;
            continue;
        }
        let dollar_index = index;
        index += 1;
        if index >= replacement.len() {
            output.push(unit);
            break;
        }
        let next = replacement[index];
        if next == byte(b'$') {
            output.push(next);
            index += 1;
        } else if next == byte(b'&') {
            output.extend_from_slice(&matched.units);
            index += 1;
        } else if is_digit_unit(next) {
            let start = index;
            while index < replacement.len() && is_digit_unit(replacement[index]) {
                index += 1;
            }
            let group = parse_small_number(&replacement[start..index])
                .and_then(|number| matched.groups.get(number));
            match group {
                Some(group) => output.extend_from_slice(&group.units),
                None => output.extend_from_slice(&replacement[dollar_index..index]),
            }
        } else if next == byte(b'{') {
            let content_start = index + 1;
            let mut cursor = content_start;
            while cursor < replacement.len() && replacement[cursor] != byte(b'}') {
                cursor += 1;
            }
            if cursor < replacement.len() {
                let content = &replacement[content_start..cursor];
                match find_group(matched, content) {
                    Some(group) => output.extend_from_slice(&group.units),
                    None => output.extend_from_slice(&replacement[dollar_index..=cursor]),
                }
                index = cursor + 1;
            } else {
                output.push(byte(b'$'));
            }
        } else {
            output.push(byte(b'$'));
        }
    }
}
fn find_group<'a>(matched: &'a RegexMatch, name: &[u16]) -> Option<&'a Capture> {
    if name.is_empty() {
        return None;
    }
    if name.iter().all(|&unit| is_digit_unit(unit)) {
        let index = parse_small_number(name)?;
        return matched.groups.get(index);
    }
    let wanted = String::from_utf16_lossy(name);
    matched
        .groups
        .iter()
        .find(|group| crate::ops::names_equal_ci(&group.name, &wanted))
}

fn parse_small_number(units: &[u16]) -> Option<usize> {
    let mut value = 0usize;
    for &unit in units {
        let digit = (unit - byte(b'0')) as usize;
        value = value.checked_mul(10)?.checked_add(digit)?;
    }
    Some(value)
}

fn pattern_error(detail: impl AsRef<str>) -> RuntimeError {
    RuntimeError::Bsl(format!(
        "Недопустимый шаблон регулярного выражения: {}",
        detail.as_ref()
    ))
}

fn byte(value: u8) -> u16 {
    value as u16
}

fn is_digit_unit(unit: u16) -> bool {
    unit >= byte(b'0') && unit <= byte(b'9')
}

fn is_ascii_letter(unit: u16) -> bool {
    (byte(b'a')..=byte(b'z')).contains(&unit) || (byte(b'A')..=byte(b'Z')).contains(&unit)
}

fn is_ascii_alphanumeric(unit: u16) -> bool {
    is_ascii_letter(unit) || is_digit_unit(unit)
}

fn is_digit_unit_unicode(unit: u16) -> bool {
    if is_digit_unit(unit) {
        true
    } else {
        char::from_u32(unit as u32)
            .map(char::is_numeric)
            .unwrap_or(false)
    }
}

fn is_space_unit(unit: u16) -> bool {
    matches!(
        unit,
        0x09..=0x0D
            | 0x20
            | 0x85
            | 0xA0
            | 0x1680
            | 0x2000..=0x200A
            | 0x2028
            | 0x2029
            | 0x202F
            | 0x205F
            | 0x3000
    )
}

fn is_word_unit(unit: u16) -> bool {
    if unit < 0x80 {
        is_ascii_alphanumeric(unit) || unit == byte(b'_')
    } else {
        char::from_u32(unit as u32)
            .map(|character| character.is_alphanumeric() || character == '_')
            .unwrap_or(false)
    }
}

fn class_item_for_escape(unit: u16) -> Option<ClassItem> {
    if unit == byte(b'd') {
        Some(ClassItem::Digit)
    } else if unit == byte(b'D') {
        Some(ClassItem::NotDigit)
    } else if unit == byte(b's') {
        Some(ClassItem::Space)
    } else if unit == byte(b'S') {
        Some(ClassItem::NotSpace)
    } else if unit == byte(b'w') {
        Some(ClassItem::Word)
    } else if unit == byte(b'W') {
        Some(ClassItem::NotWord)
    } else {
        None
    }
}

fn fold_unit(unit: u16) -> u16 {
    if unit < 0x80 {
        if (byte(b'A')..=byte(b'Z')).contains(&unit) {
            unit + 32
        } else {
            unit
        }
    } else if (0x0410..=0x042F).contains(&unit) {
        // Basic Cyrillic uppercase А-Я -> а-я.
        unit + 0x20
    } else if (0x0400..=0x040F).contains(&unit) {
        // Cyrillic uppercase Ѐ-Џ -> ѐ-џ.
        unit + 0x50
    } else if (0x0460..=0x0481).contains(&unit) && unit % 2 == 0 {
        // Archaic Cyrillic pairs are adjacent; even code units are uppercase.
        unit + 1
    } else if let Some(character) = char::from_u32(unit as u32) {
        let mut lowered = character.to_lowercase();
        if let Some(first) = lowered.next() {
            if lowered.next().is_none() {
                let code = first as u32;
                if code <= 0xFFFF {
                    return code as u16;
                }
            }
        }
        unit
    } else {
        unit
    }
}

#[inline]
fn units_equal(left: u16, right: u16, ignore_case: bool) -> bool {
    if left == right {
        return true;
    }
    if !ignore_case {
        return false;
    }
    if left < 0x80 && right < 0x80 {
        let lower = |u: u16| {
            if (byte(b'A')..=byte(b'Z')).contains(&u) {
                u + 32
            } else {
                u
            }
        };
        return lower(left) == lower(right);
    }
    fold_unit(left) == fold_unit(right)
}

// Runtime object integration.

fn expect_method_args(
    name: &str,
    args: &[Value],
    expected: usize,
) -> Result<(), RuntimeError> {
    if args.len() < expected {
        return Err(RuntimeError::InsufficientArguments(name.to_string()));
    }
    if args.len() > expected {
        let expected_label = match expected {
            0 => "0 аргументов",
            1 => "1 аргумент",
            2 => "2 аргумента",
            _ => "неверное число аргументов",
        };
        return Err(RuntimeError::TypeMismatch {
            expected: expected_label,
            actual: args.len().to_string(),
        });
    }
    Ok(())
}

fn string_argument<'a>(
    rt: &'a Runtime,
    value: Value,
) -> Result<std::borrow::Cow<'a, [u16]>, RuntimeError> {
    if value.tag() != ValueTag::Str {
        return Err(RuntimeError::TypeMismatch {
            expected: "Строка",
            actual: ops::type_name(&rt.heap, value),
        });
    }
    Ok(std::borrow::Cow::Borrowed(ops::string_units(
        &rt.heap,
        value,
    )?))
}

fn pattern_state(heap: &Heap, id: ObjId) -> Result<&RegexPatternState, RuntimeError> {
    match heap.get(id)? {
        HeapObject::RegexPattern(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался объект РегулярноеВыражение".to_string(),
        )),
    }
}

fn match_collection_state(
    heap: &Heap,
    id: ObjId,
) -> Result<&RegexMatchCollectionState, RuntimeError> {
    match heap.get(id)? {
        HeapObject::RegexMatchCollection(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидалась коллекция совпадений регулярного выражения".to_string(),
        )),
    }
}

fn match_state(heap: &Heap, id: ObjId) -> Result<&RegexMatchState, RuntimeError> {
    match heap.get(id)? {
        HeapObject::RegexMatch(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался объект СовпадениеРегулярногоВыражения".to_string(),
        )),
    }
}

fn group_collection_state(
    heap: &Heap,
    id: ObjId,
) -> Result<&RegexGroupCollectionState, RuntimeError> {
    match heap.get(id)? {
        HeapObject::RegexGroupCollection(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидалась коллекция групп регулярного выражения".to_string(),
        )),
    }
}

fn group_state(heap: &Heap, id: ObjId) -> Result<&RegexGroupState, RuntimeError> {
    match heap.get(id)? {
        HeapObject::RegexGroup(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался объект ГруппаРегулярногоВыражения".to_string(),
        )),
    }
}

pub(crate) fn new_pattern_object(
    rt: &mut Runtime,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.is_empty() {
        return Err(RuntimeError::Bsl(
            "Недостаточно фактических параметров: не указан шаблон регулярного выражения"
                .to_string(),
        ));
    }
    if args.len() > 1 {
        return Err(RuntimeError::Bsl(
            "Слишком много фактических параметров для конструктора РегулярноеВыражение"
                .to_string(),
        ));
    }
    let argument = args[0];
    if argument.tag() != ValueTag::Str {
        return Err(RuntimeError::TypeMismatch {
            expected: "Строка",
            actual: ops::type_name(&rt.heap, argument),
        });
    }
    let pattern = ops::string_units(&rt.heap, argument)?;
    let regex = Regex::compile_utf16(pattern)?;
    let id = rt.heap.alloc(HeapObject::RegexPattern(Box::new(RegexPatternState {
        regex,
        ignore_case: true,
        multiline: true,
    })));
    Ok(Value::obj(id))
}

pub(crate) fn alloc_match(rt: &mut Runtime, mat: RegexMatch) -> Value {
    let id = rt
        .heap
        .alloc(HeapObject::RegexMatch(Box::new(RegexMatchState { mat })));
    Value::obj(id)
}

pub(crate) fn alloc_group(rt: &mut Runtime, group: Capture) -> Value {
    let id = rt
        .heap
        .alloc(HeapObject::RegexGroup(Box::new(RegexGroupState { group })));
    Value::obj(id)
}

fn alloc_match_collection(rt: &mut Runtime, matches: Vec<RegexMatch>) -> Value {
    let id = rt
        .heap
        .alloc(HeapObject::RegexMatchCollection(RegexMatchCollectionState {
            matches,
        }));
    Value::obj(id)
}

fn alloc_group_collection(rt: &mut Runtime, groups: Vec<Capture>) -> Value {
    let id = rt
        .heap
        .alloc(HeapObject::RegexGroupCollection(RegexGroupCollectionState {
            groups,
        }));
    Value::obj(id)
}

pub(crate) fn is_pattern_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "совпадает"
            | "ismatch"
            | "найтисовпадения"
            | "matches"
            | "разделить"
            | "split"
            | "заменить"
            | "replace"
    )
}

pub(crate) fn is_match_collection_method(name: &str) -> bool {
    matches!(crate::ops::lower_name(name).as_str(), "количество" | "count")
}

pub(crate) fn is_group_collection_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "количество" | "count" | "поимени" | "fromname"
    )
}

pub(crate) fn pattern_member_get(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let lower = crate::ops::lower_name(name);
    match lower.as_str() {
        "игнорироватьрегистр" | "ignorecase" => {
            Ok(Some(Value::bool(pattern_state(&rt.heap, id)?.ignore_case)))
        }
        "многострочный" | "multiline" => {
            Ok(Some(Value::bool(pattern_state(&rt.heap, id)?.multiline)))
        }
        _ if is_pattern_method(&lower) => Ok(Some(rt.make_bound_method(Value::obj(id), name))),
        _ => Ok(None),
    }
}

pub(crate) fn pattern_member_set(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
    value: Value,
) -> Result<(), RuntimeError> {
    match crate::ops::lower_name(name).as_str() {
        "игнорироватьрегистр" | "ignorecase" => {
            let flag = bool_argument(rt, value)?;
            match rt.heap.get_mut(id)? {
                HeapObject::RegexPattern(state) => {
                    state.ignore_case = flag;
                    Ok(())
                }
                _ => Err(RuntimeError::InvalidOperand(
                    "Ожидался объект РегулярноеВыражение".to_string(),
                )),
            }
        }
        "многострочный" | "multiline" => {
            let flag = bool_argument(rt, value)?;
            match rt.heap.get_mut(id)? {
                HeapObject::RegexPattern(state) => {
                    state.multiline = flag;
                    Ok(())
                }
                _ => Err(RuntimeError::InvalidOperand(
                    "Ожидался объект РегулярноеВыражение".to_string(),
                )),
            }
        }
        _ => Err(RuntimeError::UnknownMember(name.to_string())),
    }
}

fn bool_argument(rt: &Runtime, value: Value) -> Result<bool, RuntimeError> {
    if value.tag() == ValueTag::Bool {
        Ok(value.as_bool().unwrap_or(false))
    } else {
        Err(RuntimeError::TypeMismatch {
            expected: "Булево",
            actual: ops::type_name(&rt.heap, value),
        })
    }
}

pub(crate) fn match_collection_member_get(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Option<Value> {
    if is_match_collection_method(name) {
        Some(rt.make_bound_method(Value::obj(id), name))
    } else {
        None
    }
}

pub(crate) fn group_collection_member_get(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Option<Value> {
    if is_group_collection_method(name) {
        Some(rt.make_bound_method(Value::obj(id), name))
    } else {
        None
    }
}

pub(crate) fn match_member_get(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let lower = crate::ops::lower_name(name);
    match lower.as_str() {
        "длина" | "length" => {
            let length = match_state(&rt.heap, id)?.mat.length;
            Ok(Some(Value::int(length as i64)))
        }
        "индекс" | "index" => {
            let start = match_state(&rt.heap, id)?.mat.start;
            Ok(Some(Value::int(start as i64)))
        }
        "значение" | "value" => {
            let units = match_state(&rt.heap, id)?.mat.units.clone();
            Ok(Some(rt.alloc_string_utf16(units)))
        }
        "группы" | "groups" => {
            let groups = match_state(&rt.heap, id)?.mat.groups.clone();
            Ok(Some(alloc_group_collection(rt, groups)))
        }
        _ => Ok(None),
    }
}

pub(crate) fn group_member_get(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let lower = crate::ops::lower_name(name);
    match lower.as_str() {
        "длина" | "length" => {
            let length = group_state(&rt.heap, id)?.group.length;
            Ok(Some(Value::int(length as i64)))
        }
        "индекс" | "index" => {
            let start = group_state(&rt.heap, id)?.group.start;
            Ok(Some(Value::int(start as i64)))
        }
        "значение" | "value" => {
            let units = group_state(&rt.heap, id)?.group.units.clone();
            Ok(Some(rt.alloc_string_utf16(units)))
        }
        "имя" | "name" => {
            let group_name = group_state(&rt.heap, id)?.group.name.clone();
            Ok(Some(rt.alloc_string(&group_name)))
        }
        _ => Ok(None),
    }
}

pub(crate) fn call_pattern_method(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = rt.deref_args(args)?;
    match crate::ops::lower_name(name).as_str() {
        "совпадает" | "ismatch" => {
            expect_method_args(name, &args, 1)?;
            let input = string_argument(rt, args[0])?;
            let matched = {
                let state = pattern_state(&rt.heap, id)?;
                state.regex.is_match(
                    &input,
                    RegexFlags {
                        ignore_case: state.ignore_case,
                        multiline: state.multiline,
                    },
                )?
            };
            Ok(Value::bool(matched))
        }
        "найтисовпадения" | "matches" => {
            expect_method_args(name, &args, 1)?;
            let input = string_argument(rt, args[0])?;
            let matches = {
                let state = pattern_state(&rt.heap, id)?;
                state.regex.find_all(
                    &input,
                    RegexFlags {
                        ignore_case: state.ignore_case,
                        multiline: state.multiline,
                    },
                )?
            };
            Ok(alloc_match_collection(rt, matches))
        }
        "разделить" | "split" => {
            expect_method_args(name, &args, 1)?;
            let input = string_argument(rt, args[0])?;
            let parts = {
                let state = pattern_state(&rt.heap, id)?;
                state.regex.split(
                    &input,
                    RegexFlags {
                        ignore_case: state.ignore_case,
                        multiline: state.multiline,
                    },
                )?
            };
            let items = parts
                .into_iter()
                .map(|part| rt.alloc_string_utf16(part))
                .collect();
            Ok(rt.alloc_array(items))
        }
        "заменить" | "replace" => {
            expect_method_args(name, &args, 2)?;
            let input = string_argument(rt, args[0])?;
            let replacement = string_argument(rt, args[1])?;
            let result = {
                let state = pattern_state(&rt.heap, id)?;
                state.regex.replace_all(
                    &input,
                    &replacement,
                    RegexFlags {
                        ignore_case: state.ignore_case,
                        multiline: state.multiline,
                    },
                )?
            };
            Ok(rt.alloc_string_utf16(result))
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn call_match_collection_method(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = rt.deref_args(args)?;
    match crate::ops::lower_name(name).as_str() {
        "количество" | "count" => {
            expect_method_args(name, &args, 0)?;
            let length = match_collection_state(&rt.heap, id)?.matches.len();
            Ok(Value::int(length as i64))
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn call_group_collection_method(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = rt.deref_args(args)?;
    match crate::ops::lower_name(name).as_str() {
        "количество" | "count" => {
            expect_method_args(name, &args, 0)?;
            let length = group_collection_state(&rt.heap, id)?.groups.len();
            Ok(Value::int(length as i64))
        }
        "поимени" | "fromname" => {
            expect_method_args(name, &args, 1)?;
            let group_name = string_argument(rt, args[0])?;
            let wanted = String::from_utf16_lossy(&group_name);
            let found = group_collection_state(&rt.heap, id)?
                .groups
                .iter()
                .find(|group| crate::ops::names_equal_ci(&group.name, &wanted))
                .cloned();
            match found {
                Some(group) => Ok(alloc_group(rt, group)),
                None => Err(RuntimeError::Bsl(format!(
                    "Группа с именем '{}' не найдена",
                    String::from_utf16_lossy(&group_name)
                ))),
            }
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn match_collection_index_get(
    rt: &mut Runtime,
    id: ObjId,
    index: Value,
) -> Result<Value, RuntimeError> {
    let numeric = ops::index_to_i64(&rt.heap, index)?;
    let matched = {
        let state = match_collection_state(&rt.heap, id)?;
        let position = ops::zero_based_position(numeric, state.matches.len())?;
        state.matches[position].clone()
    };
    Ok(alloc_match(rt, matched))
}

pub(crate) fn group_collection_index_get(
    rt: &mut Runtime,
    id: ObjId,
    index: Value,
) -> Result<Value, RuntimeError> {
    let numeric = ops::index_to_i64(&rt.heap, index)?;
    let group = {
        let state = group_collection_state(&rt.heap, id)?;
        let position = ops::zero_based_position(numeric, state.groups.len())?;
        state.groups[position].clone()
    };
    Ok(alloc_group(rt, group))
}

pub(crate) fn match_collection_items(
    rt: &mut Runtime,
    id: ObjId,
) -> Result<Vec<Value>, RuntimeError> {
    let count = match_collection_state(&rt.heap, id)?.matches.len();
    let mut items = Vec::with_capacity(count);
    for index in 0..count {
        let matched = match_collection_state(&rt.heap, id)?.matches[index].clone();
        items.push(alloc_match(rt, matched));
    }
    Ok(items)
}

pub(crate) fn group_collection_items(
    rt: &mut Runtime,
    id: ObjId,
) -> Result<Vec<Value>, RuntimeError> {
    let count = group_collection_state(&rt.heap, id)?.groups.len();
    let mut items = Vec::with_capacity(count);
    for index in 0..count {
        let group = group_collection_state(&rt.heap, id)?.groups[index].clone();
        items.push(alloc_group(rt, group));
    }
    Ok(items)
}

// ---------------------------------------------------------------------------
// 1C:Enterprise 8.3.23+ regex global functions and result objects.
// ---------------------------------------------------------------------------

fn expect_builtin_args(
    name: &str,
    args: &[Value],
    minimum: usize,
    maximum: usize,
) -> Result<(), RuntimeError> {
    if args.len() < minimum {
        return Err(RuntimeError::InsufficientArguments(name.to_string()));
    }
    if args.len() > maximum {
        return Err(RuntimeError::TypeMismatch {
            expected: "ожидалось другое число аргументов",
            actual: args.len().to_string(),
        });
    }
    Ok(())
}

fn invalid_regex_parameter(label: &str) -> RuntimeError {
    RuntimeError::Bsl(format!("Недопустимое значение параметра: {label}"))
}

fn optional_regex_bool(
    rt: &Runtime,
    arg: Option<&Value>,
    default: bool,
) -> Result<bool, RuntimeError> {
    match arg.copied() {
        None => Ok(default),
        Some(value)
            if matches!(
                value.tag(),
                ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
            ) =>
        {
            Ok(default)
        }
        Some(value) if value.tag() == ValueTag::Bool => {
            Ok(value.as_bool().unwrap_or(false))
        }
        Some(value) => Err(RuntimeError::TypeMismatch {
            expected: "Булево",
            actual: ops::type_name(&rt.heap, value),
        }),
    }
}

fn optional_regex_int(
    rt: &Runtime,
    arg: Option<&Value>,
    default: i64,
    label: &str,
) -> Result<i64, RuntimeError> {
    match arg.copied() {
        None => Ok(default),
        Some(value)
            if matches!(
                value.tag(),
                ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
            ) =>
        {
            Ok(default)
        }
        Some(value) if value.tag() == ValueTag::Int => Ok(value.as_int().unwrap_or(0)),
        Some(value) if value.tag() == ValueTag::Decimal => {
            ops::index_to_i64(&rt.heap, value).map_err(|_| invalid_regex_parameter(label))
        }
        Some(_) => Err(invalid_regex_parameter(label)),
    }
}

fn regex_flags(ignore_case: bool, multiline: bool) -> RegexFlags {
    RegexFlags {
        ignore_case,
        multiline,
    }
}

fn alloc_search_result(rt: &mut Runtime, mat: Option<RegexMatch>) -> Value {
    let id = rt
        .heap
        .alloc(HeapObject::RegexSearchResult(Box::new(RegexSearchResultState {
            mat,
        })));
    Value::obj(id)
}

fn alloc_search_group(rt: &mut Runtime, group: Capture) -> Value {
    let id = rt
        .heap
        .alloc(HeapObject::RegexSearchGroup(Box::new(RegexSearchGroupState {
            group,
        })));
    Value::obj(id)
}

fn search_result_state(
    heap: &Heap,
    id: ObjId,
) -> Result<&RegexSearchResultState, RuntimeError> {
    match heap.get(id)? {
        HeapObject::RegexSearchResult(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался объект РезультатПоискаПоРегулярномуВыражению".to_string(),
        )),
    }
}

fn search_group_state(heap: &Heap, id: ObjId) -> Result<&RegexSearchGroupState, RuntimeError> {
    match heap.get(id)? {
        HeapObject::RegexSearchGroup(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался объект ГруппаРезультатаПоискаПоРегулярномуВыражению".to_string(),
        )),
    }
}

pub(crate) fn is_search_result_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "получитьгруппы" | "getgroups"
    )
}

pub(crate) fn search_result_member_get(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let lower = crate::ops::lower_name(name);
    match lower.as_str() {
        "длина" | "length" => {
            let length = search_result_state(&rt.heap, id)?
                .mat
                .as_ref()
                .map(|mat| mat.length)
                .unwrap_or(0);
            Ok(Some(Value::int(length as i64)))
        }
        "значение" | "value" => {
            let units = search_result_state(&rt.heap, id)?
                .mat
                .as_ref()
                .map(|mat| mat.units.clone())
                .unwrap_or_default();
            Ok(Some(rt.alloc_string_utf16(units)))
        }
        "начальнаяпозиция" | "startindex" => {
            let start = search_result_state(&rt.heap, id)?
                .mat
                .as_ref()
                .map(|mat| mat.start + 1)
                .unwrap_or(0);
            Ok(Some(Value::int(start as i64)))
        }
        _ if is_search_result_method(&lower) => {
            Ok(Some(rt.make_bound_method(Value::obj(id), name)))
        }
        _ => Ok(None),
    }
}

pub(crate) fn search_group_member_get(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let lower = crate::ops::lower_name(name);
    match lower.as_str() {
        "длина" | "length" => {
            let group = &search_group_state(&rt.heap, id)?.group;
            Ok(Some(Value::int(if group.matched {
                group.length as i64
            } else {
                0
            })))
        }
        "значение" | "value" => {
            let units = search_group_state(&rt.heap, id)?.group.units.clone();
            Ok(Some(rt.alloc_string_utf16(units)))
        }
        "начальнаяпозиция" | "startindex" => {
            let group = &search_group_state(&rt.heap, id)?.group;
            Ok(Some(Value::int(if group.matched {
                (group.start + 1) as i64
            } else {
                0
            })))
        }
        _ => Ok(None),
    }
}

pub(crate) fn call_search_result_method(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = rt.deref_args(args)?;
    match crate::ops::lower_name(name).as_str() {
        "получитьгруппы" | "getgroups" => {
            expect_method_args(name, &args, 0)?;
            let groups = search_result_state(&rt.heap, id)?
                .mat
                .as_ref()
                .map(|mat| mat.groups.clone())
                .unwrap_or_default();
            let items = groups
                .into_iter()
                .map(|group| alloc_search_group(rt, group))
                .collect();
            Ok(rt.alloc_array(items))
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

fn regex_like(
    rt: &mut Runtime,
    args: &[Value],
    name: &str,
) -> Result<Value, RuntimeError> {
    expect_builtin_args(name, args, 2, 4)?;
    let input = string_argument(rt, args[0])?;
    let pattern = string_argument(rt, args[1])?;
    let ignore_case = optional_regex_bool(rt, args.get(2), false)?;
    let multiline = optional_regex_bool(rt, args.get(3), false)?;
    let regex = Regex::compile_utf16(&pattern)?;
    let matched = regex.is_full_match(&input, regex_flags(ignore_case, multiline))?;
    Ok(Value::bool(matched))
}

fn regex_find_all(
    rt: &mut Runtime,
    args: &[Value],
    name: &str,
) -> Result<Value, RuntimeError> {
    expect_builtin_args(name, args, 2, 4)?;
    let input = string_argument(rt, args[0])?;
    let pattern = string_argument(rt, args[1])?;
    let ignore_case = optional_regex_bool(rt, args.get(2), false)?;
    let multiline = optional_regex_bool(rt, args.get(3), false)?;
    let regex = Regex::compile_utf16(&pattern)?;
    let matches = regex.find_all(&input, regex_flags(ignore_case, multiline))?;
    let items = matches
        .into_iter()
        .map(|mat| alloc_search_result(rt, Some(mat)))
        .collect();
    Ok(rt.alloc_array(items))
}

fn regex_replace(
    rt: &mut Runtime,
    args: &[Value],
    name: &str,
) -> Result<Value, RuntimeError> {
    expect_builtin_args(name, args, 3, 5)?;
    let input = string_argument(rt, args[0])?;
    let pattern = string_argument(rt, args[1])?;
    let replacement = string_argument(rt, args[2])?;
    let ignore_case = optional_regex_bool(rt, args.get(3), false)?;
    let multiline = optional_regex_bool(rt, args.get(4), false)?;
    let regex = Regex::compile_utf16(&pattern)?;
    let result = regex.replace_all(
        &input,
        &replacement,
        regex_flags(ignore_case, multiline),
    )?;
    Ok(rt.alloc_string_utf16(result))
}

fn regex_find(
    rt: &mut Runtime,
    args: &[Value],
    name: &str,
) -> Result<Value, RuntimeError> {
    expect_builtin_args(name, args, 2, 7)?;
    let input = string_argument(rt, args[0])?;
    let pattern = string_argument(rt, args[1])?;
    let from_end = match args.get(2).copied() {
        None => false,
        Some(value)
            if matches!(
                value.tag(),
                ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
            ) =>
        {
            false
        }
        Some(value) => match value.tag() {
            ValueTag::Int | ValueTag::Decimal => {
                let direction = optional_regex_int(rt, Some(&value), 0, "направление поиска")?;
                match direction {
                    0 => false,
                    1 => true,
                    _ => return Err(invalid_regex_parameter("направление поиска")),
                }
            }
            _ => return Err(invalid_regex_parameter("направление поиска")),
        },
    };
    let default_start = if from_end {
        input.len().max(1) as i64
    } else {
        1
    };
    let start = optional_regex_int(rt, args.get(3), default_start, "начальная позиция")?;
    if start < 1
        || (input.len() > 0 && start as u128 > input.len() as u128)
        || (input.is_empty() && start != 1)
    {
        return Err(invalid_regex_parameter("начальная позиция"));
    }
    let occurrence = optional_regex_int(rt, args.get(4), 1, "номер вхождения")?;
    if occurrence == 0 {
        return Err(invalid_regex_parameter("номер вхождения"));
    }
    let ignore_case = optional_regex_bool(rt, args.get(5), false)?;
    let multiline = optional_regex_bool(rt, args.get(6), false)?;
    let regex = Regex::compile_utf16(&pattern)?;
    let flags = regex_flags(ignore_case, multiline);
    if occurrence < 0 {
        return Ok(alloc_search_result(rt, None));
    }
    let occurrence = occurrence as usize;
    let found = if from_end {
        let matches = regex.find_all(&input, flags)?;
        let limit = start as usize;
        let mut remaining = occurrence;
        let mut selected = None;
        for mat in matches.into_iter().rev() {
            if mat.start < limit {
                remaining -= 1;
                if remaining == 0 {
                    selected = Some(mat);
                    break;
                }
            }
        }
        selected
    } else {
        regex.find_nth_from(&input, (start - 1) as usize, occurrence, flags)?
    };
    Ok(alloc_search_result(rt, found))
}

/// Implements the 1C:Enterprise 8.3.23+ regex global functions.
pub(crate) fn call_builtin(
    rt: &mut Runtime,
    name: &str,
    args: &[Value],
) -> Option<Result<Value, RuntimeError>> {
    let result = match crate::ops::lower_name(name).as_str() {
        "стрподобнапорегулярномувыражению" | "strlikebyregularexpression" => {
            regex_like(rt, args, name)
        }
        "стрнайтипорегулярномувыражению" | "strfindbyregularexpression" => {
            regex_find(rt, args, name)
        }
        "стрнайтивсепорегулярномувыражению" | "strfindallbyregularexpression" => {
            regex_find_all(rt, args, name)
        }
        "стрзаменитьпорегулярномувыражению" | "strreplacebyregularexpression" => {
            regex_replace(rt, args, name)
        }
        _ => return None,
    };
    Some(result)
}
