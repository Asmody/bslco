//! Pure literal semantics shared by the compiler optimizer and the runtime:
//! fixed-point `Decimal`, numeric/string literal decoding and encoding, and
//! the literal error type. No dependencies, no OS access, no heap.

pub mod decimal;
pub mod error;
pub mod number;
pub mod string;

pub use decimal::{Decimal, MAX_SCALE};
pub use error::RuntimeError;
pub use number::{parse_number_literal, parse_number_text, NumberLiteral, ParsedNumber};
pub use string::{decode_string_literal, encode_string_literal};
