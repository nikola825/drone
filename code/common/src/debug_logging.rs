#![allow(dead_code)]
use core::fmt::Write;

use zerocopy::IntoBytes;

use crate::shared_objects::DebugLog;

const LOG_BUFFER_SIZE: usize = 512;

pub struct LoggingBuffer<'a> {
    buffer: &'a mut [u8],
    head: usize,
    tail: usize,
    count: usize,
    capacity: usize,
}

impl<'a> LoggingBuffer<'a> {
    pub const fn new(buffer: &'a mut [u8]) -> Self {
        let capacity = buffer.len();
        Self {
            buffer: buffer,
            head: 0,
            tail: 0,
            count: 0,
            capacity,
        }
    }

    pub fn write_string(&mut self, s: &str) {
        let string_bytes = s.as_bytes();

        let capacity_remaining = self.capacity - self.count;
        let bytes_to_copy = string_bytes.len().min(capacity_remaining);
        let string_bytes = &string_bytes[..bytes_to_copy];

        let first_chunk_capacity = self.capacity - self.head;
        let first_chunk_size = string_bytes.len().min(first_chunk_capacity);
        let second_chunk_size = string_bytes.len() - first_chunk_size;

        let first_chunk = &string_bytes[..first_chunk_size];

        let _ = first_chunk.write_to_prefix(&mut self.buffer[self.head..]);

        self.head = (self.head + first_chunk_size) % self.capacity;

        if second_chunk_size > 0 {
            let second_chunk = &string_bytes[first_chunk_size..];
            let _ = second_chunk.write_to_prefix(&mut self.buffer[self.head..]);
            self.head = (self.head + second_chunk_size) % self.capacity;
        }

        self.count += bytes_to_copy;
    }

    pub fn read_bytes(&mut self, output: &mut [u8]) -> usize {
        let data_to_read = output.len().min(self.count);

        let first_chunk_size = data_to_read.min(self.capacity - self.tail);
        let second_chunk_size = data_to_read - first_chunk_size;

        let first_chunk = &self.buffer[self.tail..self.tail + first_chunk_size];
        let _ = first_chunk.write_to_prefix(output);

        self.tail = (self.tail + first_chunk_size) % self.capacity;

        if second_chunk_size > 0 {
            let second_chunk = &self.buffer[self.tail..self.tail + second_chunk_size];
            let _ = second_chunk.write_to_prefix(&mut output[first_chunk_size..]);
            self.tail = (self.tail + second_chunk_size) % self.capacity;
        }

        self.count -= data_to_read;
        return data_to_read;
    }

    pub fn read_zero_terminated_bytes(&mut self, output: &mut [u8]) {
        let output_len = output.len();

        let bytes_read = self.read_bytes(&mut output[..output_len - 1]);
        if output_len > 0 {
            if bytes_read == 0 {
                output[0] = 0;
            } else {
                output[bytes_read] = 0;
            }
        }
    }

    pub fn write_log_fmt(&mut self, args: core::fmt::Arguments<'_>) {
        let _ = self.write_fmt(args);
        self.write_string("\n");
    }

    pub fn take_log(&mut self) -> Option<DebugLog> {
        if self.count == 0 {
            return None;
        }

        let mut log = DebugLog::new();
        self.read_zero_terminated_bytes(&mut log.line);

        Some(log)
    }
}

impl<'a> core::fmt::Write for LoggingBuffer<'a> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.write_string(s);

        Ok(())
    }
}

#[cfg(test)]
pub mod tests {
    extern crate std;
    use crate::debug_logging::{LOG_BUFFER_SIZE, LoggingBuffer};

    #[test]
    fn test_logging_buffer() {
        let mut raw_buf = [0; 17];
        let mut log_buf = LoggingBuffer::new(&mut raw_buf);

        for _ in 0..7 * 16 {
            for i in 0..3 {
                log_buf.write_string("ABCDEFG");
                log_buf.write_string("ABCDEFG");
                log_buf.write_string("ABCDEFG");
            }

            for i in 0..3 {
                let mut test_output = [0; 8];
                log_buf.read_zero_terminated_bytes(&mut test_output);
                let terminator = test_output.iter().position(|x| *x == 0).unwrap();
                let parsed_string: std::string::String =
                    std::string::String::from_utf8_lossy(&test_output[..terminator]).into();
                if i == 2 {
                    assert_eq!(parsed_string, "ABC");
                } else {
                    assert_eq!(parsed_string, "ABCDEFG");
                }
            }
        }
    }
}
