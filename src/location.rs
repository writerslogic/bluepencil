use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

#[derive(Debug, Clone)]
pub struct LineIndex {
    starts: Vec<usize>,
    index: SourceIndex,
}

impl LineIndex {
    pub fn shrink_to_fit(&mut self) {
        self.starts.shrink_to_fit();
        self.index.checkpoints.shrink_to_fit();
    }
    pub fn source_index(&self) -> &SourceIndex {
        &self.index
    }
    pub fn retained_bytes(&self) -> usize {
        self.starts.capacity() * std::mem::size_of::<usize>()
            + self.index.checkpoints.capacity() * std::mem::size_of::<SourcePosition>()
    }
    pub fn replace(&mut self, source: &str, span: crate::Span, replacement: &str) {
        self.index.replace(source, span, replacement);
        let first = self.starts.partition_point(|&start| start <= span.start);
        let last = self.starts.partition_point(|&start| start <= span.end);
        let shift = replacement.len() as isize - span.len() as isize;
        let inserted = replacement.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| span.start + i + 1);
        self.starts.splice(first..last, inserted);
        // Old suffix offsets have not moved yet; use the number of inserted line starts.
        let inserted_count = replacement.bytes().filter(|&b| b == b'\n').count();
        for start in &mut self.starts[first + inserted_count..] {
            *start = start.wrapping_add_signed(shift);
        }
    }
    pub fn new(text: &str) -> Self {
        let mut starts = vec![0];
        starts.extend(text.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i + 1));
        Self { starts, index: SourceIndex::new(text) }
    }

    pub fn utf16_position(&self, text: &str, offset: usize) -> Position {
        let p = self.index.position(text, offset);
        Position { line: p.line, column: p.utf16_column }
    }

    /// One-based line and UTF-16 column; rejects the middle of surrogate pairs.
    pub fn byte_offset(&self, text: &str, line: usize, column: usize) -> Option<usize> {
        let start = *self.starts.get(line.checked_sub(1)?)?;
        let end = self.starts.get(line).copied().unwrap_or(text.len());
        let units = self.index.position(text, start).utf16.checked_add(column.checked_sub(1)?)?;
        let byte = self.index.checked_byte(text, units)?;
        (byte <= end && self.index.position(text, byte).line == line).then_some(byte)
    }

    /// One-based line and column (columns count characters, not bytes).
    pub fn position(&self, text: &str, offset: usize) -> Position {
        let p = self.index.position(text, offset);
        Position { line: p.line, column: p.column }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SourcePosition {
    pub byte: usize,
    pub utf16: usize,
    pub line: usize,
    pub column: usize,
    pub utf16_column: usize,
}

impl SourcePosition {
    fn advance(&mut self, character: char) {
        self.byte += character.len_utf8();
        self.utf16 += character.len_utf16();
        if character == '\n' {
            self.line += 1;
            self.column = 1;
            self.utf16_column = 1;
        } else {
            self.column += 1;
            self.utf16_column += character.len_utf16();
        }
    }
}

#[derive(Debug, Clone)]
pub struct SourceIndex {
    checkpoints: Vec<SourcePosition>,
    pub length: usize,
}

impl SourceIndex {
    pub fn new(source: &str) -> Self {
        let mut position = SourcePosition { byte: 0, utf16: 0, line: 1, column: 1, utf16_column: 1 };
        let mut checkpoints = vec![position];
        for character in source.chars() {
            position.advance(character);
            if position.byte - checkpoints.last().unwrap().byte >= 1024 {
                checkpoints.push(position);
            }
        }
        Self { checkpoints, length: position.utf16 }
    }

    pub fn position(&self, source: &str, byte: usize) -> SourcePosition {
        let index = self.checkpoints.partition_point(|position| position.byte <= byte) - 1;
        let mut position = self.checkpoints[index];
        for character in source[position.byte..byte].chars() {
            position.advance(character);
        }
        position
    }

    pub fn byte(&self, source: &str, utf16: usize) -> usize {
        let index = self.checkpoints.partition_point(|position| position.utf16 <= utf16) - 1;
        let mut position = self.checkpoints[index];
        for character in source[position.byte..].chars() {
            if position.utf16 + character.len_utf16() > utf16 {
                break;
            }
            position.advance(character);
        }
        position.byte
    }
    pub fn checked_byte(&self, source: &str, utf16: usize) -> Option<usize> {
        if utf16 > self.length {
            return None;
        }
        let byte = self.byte(source, utf16);
        (self.position(source, byte).utf16 == utf16).then_some(byte)
    }

    fn replace(&mut self, source: &str, span: crate::Span, replacement: &str) {
        let base = self.checkpoints.partition_point(|p| p.byte <= span.start) - 1;
        let tail = self.checkpoints.partition_point(|p| p.byte < span.end).max(base + 1);
        let tail_byte = self.checkpoints.get(tail).map_or(source.len(), |p| p.byte);
        let old_end = self.position(source, span.end);
        let mut new_end = self.position(source, span.start);
        for c in replacement.chars() {
            new_end.advance(c);
        }
        let byte_shift = replacement.len() as isize - span.len() as isize;
        let unit_shift = new_end.utf16 as isize - old_end.utf16 as isize;
        let line_shift = new_end.line as isize - old_end.line as isize;
        let mut position = self.checkpoints[base];
        let mut checkpoint_byte = position.byte;
        let mut middle = Vec::new();
        for c in source[position.byte..span.start]
            .chars()
            .chain(replacement.chars())
            .chain(source[span.end..tail_byte].chars())
        {
            position.advance(c);
            if position.byte - checkpoint_byte >= 1024 {
                middle.push(position);
                checkpoint_byte = position.byte;
            }
        }
        for checkpoint in &mut self.checkpoints[tail..] {
            if checkpoint.line == old_end.line {
                checkpoint.column = new_end.column + (checkpoint.column - old_end.column);
                checkpoint.utf16_column = new_end.utf16_column + (checkpoint.utf16_column - old_end.utf16_column);
            }
            checkpoint.byte = checkpoint.byte.wrapping_add_signed(byte_shift);
            checkpoint.utf16 = checkpoint.utf16.wrapping_add_signed(unit_shift);
            checkpoint.line = checkpoint.line.wrapping_add_signed(line_shift);
        }
        if middle.last().is_some_and(|p| self.checkpoints.get(tail).is_some_and(|tail| p.byte == tail.byte)) {
            middle.pop();
        }
        self.checkpoints.splice(base + 1..tail, middle);
        self.length = self.length.wrapping_add_signed(unit_shift);
    }
}
