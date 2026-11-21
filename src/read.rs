use std::io::{self, Read};

use crate::object::Object;

pub struct ObjectReader {
    pub object: Object,
    pub reader: Box<dyn Read + Send>,
}

impl ObjectReader {
    #[allow(dead_code)]
    pub fn object(&self) -> &Object {
        &self.object
    }
}

impl Read for ObjectReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.reader.read(buffer)
    }
}
