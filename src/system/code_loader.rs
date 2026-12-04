use crate::common::error::MiniFnError;
use std::io::Read;

pub fn load<T: Read>(mut reader: T, text_buffer: &mut Vec<u8>) -> Result<&str, MiniFnError> {
    reader.read_to_end(text_buffer)?;
    std::str::from_utf8(text_buffer).map_err(|s| s.into())
}
