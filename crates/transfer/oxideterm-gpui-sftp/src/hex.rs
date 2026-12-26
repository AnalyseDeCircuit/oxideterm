use super::*;

#[derive(Default)]
pub(crate) struct HexPages {
    // Pages never move or change while a virtual row is being selected.
    chunks: Vec<(u64, Arc<zeroize::Zeroizing<Vec<u8>>>)>,
}
impl HexPages {
    pub fn push(&mut self, offset: u64, bytes: Arc<zeroize::Zeroizing<Vec<u8>>>) {
        self.chunks.push((offset, bytes));
    }
    pub fn line(&self, row: usize, end: u64) -> String {
        let offset = row as u64 * 16;
        let mut i = self
            .chunks
            .partition_point(|(start, _)| *start <= offset)
            .saturating_sub(1);
        let mut data = [0; 16];
        let len = end.saturating_sub(offset).min(16) as usize;
        let mut copied = 0;
        while copied < len {
            let Some((start, bytes)) = self.chunks.get(i) else {
                break;
            };
            let pos = (offset + copied as u64).saturating_sub(*start) as usize;
            let count = bytes.len().saturating_sub(pos).min(len - copied);
            if count == 0 {
                break;
            }
            data[copied..copied + count].copy_from_slice(&bytes[pos..pos + count]);
            copied += count;
            i += 1;
        }
        let mut line = oxideterm_preview::generate_hex_dump(&data[..copied], offset);
        line.pop();
        line
    }
}
