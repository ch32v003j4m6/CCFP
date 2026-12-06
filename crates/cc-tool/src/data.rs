//! Flash image data: address-ordered sections of bytes
//! (`data/data_section*.cpp` of cc-tool).

/// One continuous block of bytes at an address.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DataSection {
    pub address: usize,
    pub data: Vec<u8>,
}

impl DataSection {
    pub fn new(address: usize, data: impl Into<Vec<u8>>) -> Self {
        DataSection {
            address,
            data: data.into(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn size(&self) -> usize {
        self.data.len()
    }

    pub fn next_address(&self) -> usize {
        self.address + self.data.len()
    }

    fn overlaps(&self, other: &DataSection) -> bool {
        (self.address >= other.address && self.address < other.next_address())
            || (other.address >= self.address && other.address < self.next_address())
    }
}

/// Sections ordered by address, without overlaps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DataSectionStore {
    sections: Vec<DataSection>,
}

impl DataSectionStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sections(&self) -> &[DataSection] {
        &self.sections
    }

    pub fn lower_address(&self) -> usize {
        self.sections.first().map_or(0, |s| s.address)
    }

    /// The address after the last byte.
    pub fn upper_address(&self) -> usize {
        self.sections.last().map_or(0, |s| s.next_address())
    }

    pub fn remove_sections(&mut self) {
        self.sections.clear();
    }

    /// Adds a section. Without `overwrite` an overlap is refused (false);
    /// with it the new bytes replace the old ones.
    pub fn add_section(&mut self, section: DataSection, overwrite: bool) -> bool {
        if section.is_empty() {
            return true;
        }
        if !overwrite {
            if self.sections.iter().any(|s| s.overlaps(&section)) {
                return false;
            }
            let pos = self
                .sections
                .iter()
                .position(|s| s.address > section.address)
                .unwrap_or(self.sections.len());
            self.sections.insert(pos, section);
            self.merge_adjacent();
        } else {
            self.add_replace(section);
        }
        true
    }

    /// Adds all sections of another store.
    pub fn add_sections(&mut self, store: &DataSectionStore, overwrite: bool) -> bool {
        if !overwrite
            && store
                .sections
                .iter()
                .any(|n| self.sections.iter().any(|s| s.overlaps(n)))
        {
            return false;
        }
        for s in &store.sections {
            self.add_section(s.clone(), overwrite);
        }
        true
    }

    fn add_replace(&mut self, section: DataSection) {
        // Bytes of the old sections the new one does not cover survive.
        let start = section.address;
        let end = section.next_address();
        let mut result: Vec<DataSection> = Vec::with_capacity(self.sections.len() + 1);
        for s in self.sections.drain(..) {
            if s.next_address() <= start || s.address >= end {
                result.push(s);
                continue;
            }
            if s.address < start {
                result.push(DataSection::new(s.address, &s.data[..start - s.address]));
            }
            if s.next_address() > end {
                result.push(DataSection::new(end, &s.data[end - s.address..]));
            }
        }
        result.push(section);
        result.sort_by_key(|s| s.address);
        self.sections = result;
        self.merge_adjacent();
    }

    /// Joins sections that touch each other.
    fn merge_adjacent(&mut self) {
        let mut merged: Vec<DataSection> = Vec::with_capacity(self.sections.len());
        for s in self.sections.drain(..) {
            match merged.last_mut() {
                Some(last) if last.next_address() == s.address => last.data.extend(s.data),
                _ => merged.push(s),
            }
        }
        self.sections = merged;
    }

    /// The image from address 0 to the upper address, gaps filled.
    pub fn create_image(&self, filler: u8) -> Vec<u8> {
        let mut image = vec![filler; self.upper_address()];
        for s in &self.sections {
            image[s.address..s.next_address()].copy_from_slice(&s.data);
        }
        image
    }

    /// Number of data bytes (without the gaps).
    pub fn actual_size(&self) -> usize {
        self.sections.iter().map(|s| s.data.len()).sum()
    }

    /// The byte at an address, if a section holds it.
    pub fn byte_at(&self, address: usize) -> Option<u8> {
        self.sections
            .iter()
            .find(|s| address >= s.address && address < s.next_address())
            .map(|s| s.data[address - s.address])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_keeps_order_and_merges() {
        let mut st = DataSectionStore::new();
        assert!(st.add_section(DataSection::new(0x100, vec![1, 2]), false));
        assert!(st.add_section(DataSection::new(0x10, vec![3]), false));
        assert!(st.add_section(DataSection::new(0x102, vec![4]), false));
        assert_eq!(st.sections().len(), 2);
        assert_eq!(st.sections()[0].address, 0x10);
        assert_eq!(st.sections()[1].data, vec![1, 2, 4]);
        assert!(!st.add_section(DataSection::new(0x101, vec![9]), false));
    }

    #[test]
    fn replace_overwrites_and_keeps_tails() {
        let mut st = DataSectionStore::new();
        st.add_section(DataSection::new(0, vec![0; 8]), true);
        st.add_section(DataSection::new(6, vec![1, 1, 1, 1]), true);
        assert_eq!(st.sections().len(), 1);
        assert_eq!(st.create_image(0xFF), vec![0, 0, 0, 0, 0, 0, 1, 1, 1, 1]);
        st.add_section(DataSection::new(2, vec![7]), true);
        assert_eq!(st.byte_at(2), Some(7));
        assert_eq!(st.actual_size(), 10);
        st.add_section(DataSection::new(20, vec![5]), true);
        assert_eq!(st.upper_address(), 21);
        assert_eq!(st.create_image(0xFF)[15], 0xFF);
    }
}
