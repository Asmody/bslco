//! Minimal std-only gzip/DEFLATE decoder (RFC 1951/1952) for HTTP responses.

use crate::error::RuntimeError;
use crate::hashing::crc32;

fn bsl(message: impl Into<String>) -> RuntimeError {
    RuntimeError::Bsl(message.into())
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u64,
    bits: u8,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            buf: 0,
            bits: 0,
        }
    }

    fn read_bits(&mut self, count: u8) -> Result<u32, RuntimeError> {
        if count == 0 {
            return Ok(0);
        }
        while self.bits < count {
            if self.pos >= self.data.len() {
                return Err(bsl("Некорректные сжатые данные gzip: неожиданный конец"));
            }
            self.buf |= (self.data[self.pos] as u64) << self.bits;
            self.pos += 1;
            self.bits += 8;
        }
        let value = (self.buf & ((1u64 << count) - 1)) as u32;
        self.buf >>= count;
        self.bits -= count;
        Ok(value)
    }

    fn read_bit(&mut self) -> Result<u32, RuntimeError> {
        self.read_bits(1)
    }

    fn align_byte(&mut self) {
        self.buf = 0;
        self.bits = 0;
    }

    fn read_byte(&mut self) -> Result<u8, RuntimeError> {
        if self.pos >= self.data.len() {
            return Err(bsl("Некорректные сжатые данные gzip: неожиданный конец"));
        }
        let byte = self.data[self.pos];
        self.pos += 1;
        Ok(byte)
    }

    fn read_u16_le(&mut self) -> Result<u16, RuntimeError> {
        let low = self.read_byte()? as u16;
        let high = self.read_byte()? as u16;
        Ok(low | (high << 8))
    }
}

struct Huffman {
    max_bits: u8,
    map: std::collections::HashMap<(u8, u32), u16>,
}

impl Huffman {
    fn from_lengths(lengths: &[u8]) -> Result<Self, RuntimeError> {
        let max_bits = lengths.iter().copied().max().unwrap_or(0);
        if max_bits > 15 {
            return Err(bsl("Некорректные коды Хаффмана в gzip"));
        }
        let mut counts = vec![0u16; max_bits as usize + 1];
        for &len in lengths {
            if len > 0 {
                counts[len as usize] = counts[len as usize].saturating_add(1);
            }
        }
        let mut next_code = vec![0u32; max_bits as usize + 1];
        let mut code = 0u32;
        for bits in 1..=max_bits as usize {
            code = (code + counts[bits - 1] as u32) << 1;
            next_code[bits] = code;
        }
        let mut map = std::collections::HashMap::new();
        for (symbol, &len) in lengths.iter().enumerate() {
            if len == 0 {
                continue;
            }
            let entry = &mut next_code[len as usize];
            map.insert((len, *entry), symbol as u16);
            *entry += 1;
        }
        Ok(Self { max_bits, map })
    }

    fn decode(&self, reader: &mut BitReader<'_>) -> Result<u16, RuntimeError> {
        let mut code = 0u32;
        for len in 1..=self.max_bits {
            code = (code << 1) | reader.read_bit()?;
            if let Some(&symbol) = self.map.get(&(len, code)) {
                return Ok(symbol);
            }
        }
        Err(bsl("Некорректный код Хаффмана в gzip"))
    }
}

const LEN_BASE: [usize; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99,
    115, 131, 163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [usize; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025,
    1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12,
    12, 13, 13,
];
const CODE_LENGTH_ORDER: [u8; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

fn inflate_block_stored(reader: &mut BitReader<'_>, output: &mut Vec<u8>) -> Result<(), RuntimeError> {
    reader.align_byte();
    let length = reader.read_u16_le()? as usize;
    let complement = reader.read_u16_le()?;
    if (length as u16) != !complement {
        return Err(bsl("Некорректный размер stored-блока gzip".to_string()));
    }
    if output.len().saturating_add(length) > 64 * 1024 * 1024 {
        return Err(bsl("Слишком большой распакованный ответ gzip"));
    }
    for _ in 0..length {
        output.push(reader.read_byte()?);
    }
    Ok(())
}

fn inflate_huffman(
    reader: &mut BitReader<'_>,
    literal: &Huffman,
    distance: &Huffman,
    output: &mut Vec<u8>,
) -> Result<(), RuntimeError> {
    loop {
        let symbol = literal.decode(reader)?;
        if symbol < 256 {
            output.push(symbol as u8);
            continue;
        }
        if symbol == 256 {
            return Ok(());
        }
        let length_index = (symbol - 257) as usize;
        if length_index >= LEN_BASE.len() {
            return Err(bsl("Некорректная длина совпадения в gzip"));
        }
        let length = LEN_BASE[length_index] + reader.read_bits(LEN_EXTRA[length_index])? as usize;
        let dist_symbol = distance.decode(reader)? as usize;
        if dist_symbol >= DIST_BASE.len() {
            return Err(bsl("Некорректное расстояние совпадения в gzip"));
        }
        let dist = DIST_BASE[dist_symbol] + reader.read_bits(DIST_EXTRA[dist_symbol])? as usize;
        if dist == 0 || dist > output.len() {
            return Err(bsl("Ссылка на данные до начала буфера в gzip"));
        }
        if output.len().saturating_add(length) > 64 * 1024 * 1024 {
            return Err(bsl("Слишком большой распакованный ответ gzip"));
        }
        for _ in 0..length {
            let byte = output[output.len() - dist];
            output.push(byte);
        }
    }
}

fn inflate_fixed(reader: &mut BitReader<'_>, output: &mut Vec<u8>) -> Result<(), RuntimeError> {
    let mut literal_lengths = vec![0u8; 288];
    for (index, len) in literal_lengths.iter_mut().enumerate() {
        *len = if index <= 143 {
            8
        } else if index <= 255 {
            9
        } else if index <= 279 {
            7
        } else {
            8
        };
    }
    let literal = Huffman::from_lengths(&literal_lengths)?;
    let distance = Huffman::from_lengths(&[5u8; 32])?;
    inflate_huffman(reader, &literal, &distance, output)
}

fn inflate_dynamic(reader: &mut BitReader<'_>, output: &mut Vec<u8>) -> Result<(), RuntimeError> {
    let literal_count = reader.read_bits(5)? as usize + 257;
    let distance_count = reader.read_bits(5)? as usize + 1;
    let code_count = reader.read_bits(4)? as usize + 4;
    if literal_count > 286 || distance_count > 30 {
        return Err(bsl("Некорректные размеры таблиц gzip"));
    }
    let mut code_lengths = [0u8; 19];
    for index in 0..code_count {
        code_lengths[CODE_LENGTH_ORDER[index] as usize] = reader.read_bits(3)? as u8;
    }
    let code_huffman = Huffman::from_lengths(&code_lengths)?;
    let total = literal_count + distance_count;
    let mut lengths = Vec::with_capacity(total);
    while lengths.len() < total {
        let symbol = code_huffman.decode(reader)?;
        match symbol {
            0..=15 => lengths.push(symbol as u8),
            16 => {
                let previous = *lengths
                    .last()
                    .ok_or_else(|| bsl("Некорректный повтор длины кода gzip"))?;
                let repeat = reader.read_bits(2)? as usize + 3;
                if lengths.len() + repeat > total {
                    return Err(bsl("Переполнение таблицы длин кодов gzip"));
                }
                lengths.extend(std::iter::repeat(previous).take(repeat));
            }
            17 => {
                let repeat = reader.read_bits(3)? as usize + 3;
                if lengths.len() + repeat > total {
                    return Err(bsl("Переполнение таблицы длин кодов gzip"));
                }
                lengths.extend(std::iter::repeat(0).take(repeat));
            }
            18 => {
                let repeat = reader.read_bits(7)? as usize + 11;
                if lengths.len() + repeat > total {
                    return Err(bsl("Переполнение таблицы длин кодов gzip"));
                }
                lengths.extend(std::iter::repeat(0).take(repeat));
            }
            _ => return Err(bsl("Некорректный код длины в gzip")),
        }
    }
    let literal = Huffman::from_lengths(&lengths[..literal_count])?;
    let distance_lengths = &lengths[literal_count..];
    let distance = if distance_lengths.iter().all(|&len| len == 0) {
        Huffman::from_lengths(&[0u8; 1])?
    } else {
        Huffman::from_lengths(distance_lengths)?
    };
    inflate_huffman(reader, &literal, &distance, output)
}

fn inflate(data: &[u8]) -> Result<Vec<u8>, RuntimeError> {
    let mut reader = BitReader::new(data);
    let mut output = Vec::new();
    loop {
        let final_block = reader.read_bit()? != 0;
        let block_type = reader.read_bits(2)?;
        match block_type {
            0 => inflate_block_stored(&mut reader, &mut output)?,
            1 => inflate_fixed(&mut reader, &mut output)?,
            2 => inflate_dynamic(&mut reader, &mut output)?,
            _ => return Err(bsl("Некорректный тип блока gzip")),
        }
        if final_block {
            break;
        }
    }
    Ok(output)
}

/// Decompresses a complete gzip stream, validating the header, CRC32 and ISIZE.
pub fn decompress_gzip(data: &[u8]) -> Result<Vec<u8>, RuntimeError> {
    if data.len() < 18 || data[0] != 0x1f || data[1] != 0x8b || data[2] != 8 {
        return Err(bsl("Некорректный заголовок gzip"));
    }
    let flags = data[3];
    let mut pos = 10usize;
    if flags & 0x04 != 0 {
        if pos + 2 > data.len() {
            return Err(bsl("Некорректный заголовок gzip"));
        }
        let extra_len = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
        pos += 2 + extra_len;
    }
    if flags & 0x08 != 0 {
        while pos < data.len() && data[pos] != 0 {
            pos += 1;
        }
        if pos >= data.len() {
            return Err(bsl("Некорректный заголовок gzip"));
        }
        pos += 1;
    }
    if flags & 0x10 != 0 {
        while pos < data.len() && data[pos] != 0 {
            pos += 1;
        }
        if pos >= data.len() {
            return Err(bsl("Некорректный заголовок gzip"));
        }
        pos += 1;
    }
    if flags & 0x02 != 0 {
        pos += 2;
    }
    if pos + 8 > data.len() {
        return Err(bsl("Некорректный gzip: отсутствует трейлер"));
    }
    let compressed = &data[pos..data.len() - 8];
    let trailer = &data[data.len() - 8..];
    let expected_crc = u32::from_le_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
    let expected_size = u32::from_le_bytes([trailer[4], trailer[5], trailer[6], trailer[7]]);
    let output = inflate(compressed)?;
    if crc32(&output) != expected_crc {
        return Err(bsl("Некорректная контрольная сумма gzip"));
    }
    if output.len() as u32 != expected_size {
        return Err(bsl("Некорректный размер распакованных данных gzip"));
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::decompress_gzip;

    #[test]
    fn decompresses_static_and_dynamic_gzip_vectors() {
        let vector = hex("1f8b08000000000002ffab564aafca2c28484d51b22a292a4dad05005392988b10000000");
        assert_eq!(
            decompress_gzip(&vector).unwrap(),
            br#"{"gzipped":true}"#
        );
        let dynamic = hex("1f8b08000000000002fff348cdc9c9d75128cf2fca495154f018e58df24679a3bc511e8d790029ec57cb78050000");
        assert_eq!(decompress_gzip(&dynamic).unwrap().len(), 1400);
    }

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|index| u8::from_str_radix(&text[index..index + 2], 16).unwrap())
            .collect()
    }
}
