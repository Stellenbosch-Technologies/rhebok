use anyhow::{Context, Result};
use memmap2::Mmap;
use std::path::Path;

pub const ENTITIES_FILE: &str = "pack.entities";

const MAGIC: &[u8; 8] = b"BRNENTS1";
const HEADER: usize = 28;
const STRINGS_PER_ENTITY: usize = 3;
pub const DIGEST_BYTES: usize = 8;

pub type KeysDigest = [u8; DIGEST_BYTES];

pub fn keys_digest<'a>(keys: impl IntoIterator<Item = &'a str>) -> KeysDigest {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    for key in keys {
        hasher.update((key.len() as u64).to_le_bytes());
        hasher.update(key.as_bytes());
    }
    let full = hasher.finalize();
    let mut digest = [0u8; DIGEST_BYTES];
    digest.copy_from_slice(&full[..DIGEST_BYTES]);
    digest
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entity {
    pub key: String,
    pub name: String,
    pub kind: String,
    pub documents: u32,
}

pub fn write(dir: &Path, rows: usize, entities: &[Entity]) -> Result<()> {
    for pair in entities.windows(2) {
        anyhow::ensure!(
            pair[0].key < pair[1].key,
            "pack.entities keys must be unique and ascending: {:?} before {:?}",
            pair[0].key,
            pair[1].key
        );
    }
    let mut blob: Vec<u8> = Vec::new();
    let mut offsets: Vec<u32> = Vec::with_capacity(STRINGS_PER_ENTITY * entities.len() + 1);
    for e in entities {
        for s in [&e.key, &e.name, &e.kind] {
            offsets.push(u32::try_from(blob.len()).context("pack.entities exceeds 4 GiB")?);
            blob.extend_from_slice(s.as_bytes());
        }
    }
    offsets.push(u32::try_from(blob.len()).context("pack.entities exceeds 4 GiB")?);
    let p = dir.join(ENTITIES_FILE);
    crate::shared::infrastructure::pack::write_buffered(&p, |out| {
        use std::io::Write;
        out.write_all(MAGIC)?;
        for n in [rows, entities.len(), blob.len()] {
            out.write_all(&(n as u32).to_le_bytes())?;
        }
        out.write_all(&keys_digest(entities.iter().map(|e| e.key.as_str())))?;
        for e in entities {
            out.write_all(&e.documents.to_le_bytes())?;
        }
        for o in &offsets {
            out.write_all(&o.to_le_bytes())?;
        }
        out.write_all(&blob)
    })
}

pub struct Reader {
    map: Mmap,
    count: usize,
    digest: KeysDigest,
}

impl std::fmt::Debug for Reader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("entities::Reader")
            .field("entities", &self.count)
            .finish()
    }
}

impl Reader {
    pub fn open(dir: &Path, rows: usize) -> Result<Option<Reader>> {
        let p = dir.join(ENTITIES_FILE);
        let f = match std::fs::File::open(&p) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| format!("open {}", p.display())),
        };
        let map = unsafe { Mmap::map(&f) }.context("mmap pack.entities")?;
        anyhow::ensure!(
            map.len() >= HEADER && &map[0..8] == MAGIC,
            "{} is not a pack.entities file",
            p.display()
        );
        let field = |i: usize| u32::from_le_bytes(map[8 + 4 * i..12 + 4 * i].try_into().unwrap());
        let (declared, count, bytes) = (field(0) as usize, field(1) as usize, field(2) as usize);
        anyhow::ensure!(
            declared == rows,
            "{} declares {declared} rows against the records' {rows} rows — \
             entities from another generation would name the wrong chunks",
            p.display()
        );
        let strings = STRINGS_PER_ENTITY * count + 1;
        let want = HEADER + 4 * count + 4 * strings + bytes;
        anyhow::ensure!(
            map.len() == want,
            "{} is {} bytes but its header claims {count} entities ({want} bytes)",
            p.display(),
            map.len()
        );
        let mut digest = [0u8; DIGEST_BYTES];
        digest.copy_from_slice(&map[20..HEADER]);
        let reader = Reader { map, count, digest };
        reader
            .validate(bytes)
            .with_context(|| format!("{}", p.display()))?;
        Ok(Some(reader))
    }

    fn validate(&self, bytes: usize) -> Result<()> {
        let mut previous_end = 0;
        for i in 0..STRINGS_PER_ENTITY * self.count {
            let (start, end) = (self.offset(i), self.offset(i + 1));
            anyhow::ensure!(
                start == previous_end && start <= end && end <= bytes,
                "string {i} spans {start}..{end} in a {bytes}-byte blob"
            );
            previous_end = end;
            std::str::from_utf8(&self.blob()[start..end])
                .with_context(|| format!("string {i} is not UTF-8"))?;
        }
        anyhow::ensure!(
            previous_end == bytes,
            "the strings end at {previous_end}, not at {bytes}"
        );
        for e in 1..self.count as u32 {
            anyhow::ensure!(
                self.key(e - 1) < self.key(e),
                "keys are not unique and ascending at entity {e}"
            );
        }
        Ok(())
    }

    fn offsets_start(&self) -> usize {
        HEADER + 4 * self.count
    }

    fn blob_start(&self) -> usize {
        self.offsets_start() + 4 * (STRINGS_PER_ENTITY * self.count + 1)
    }

    fn offset(&self, i: usize) -> usize {
        let o = self.offsets_start() + 4 * i;
        u32::from_le_bytes(self.map[o..o + 4].try_into().unwrap()) as usize
    }

    fn blob(&self) -> &[u8] {
        &self.map[self.blob_start()..]
    }

    fn string(&self, e: u32, field: usize) -> Option<&str> {
        if e as usize >= self.count {
            return None;
        }
        let i = STRINGS_PER_ENTITY * e as usize + field;
        std::str::from_utf8(&self.blob()[self.offset(i)..self.offset(i + 1)]).ok()
    }

    fn key(&self, e: u32) -> Option<&str> {
        self.string(e, 0)
    }

    pub fn digest(&self) -> KeysDigest {
        self.digest
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    fn key_bytes(&self, e: u32) -> &[u8] {
        let i = STRINGS_PER_ENTITY * e as usize;
        &self.blob()[self.offset(i)..self.offset(i + 1)]
    }

    fn first_key_at_or_after(&self, key: &[u8]) -> u32 {
        let (mut lo, mut hi) = (0u32, self.count as u32);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.key_bytes(mid) < key {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }

    pub fn lookup(&self, key: &str) -> Option<u32> {
        let at = self.first_key_at_or_after(key.as_bytes());
        ((at as usize) < self.count && self.key_bytes(at) == key.as_bytes()).then_some(at)
    }

    pub fn has_key_starting_with(&self, prefix: &str) -> bool {
        let at = self.first_key_at_or_after(prefix.as_bytes());
        (at as usize) < self.count && self.key_bytes(at).starts_with(prefix.as_bytes())
    }

    pub fn name(&self, e: u32) -> Option<&str> {
        self.string(e, 1)
    }

    pub fn kind(&self, e: u32) -> Option<&str> {
        self.string(e, 2)
    }

    pub fn documents(&self, e: u32) -> Option<u32> {
        if e as usize >= self.count {
            return None;
        }
        let o = HEADER + 4 * e as usize;
        Some(u32::from_le_bytes(self.map[o..o + 4].try_into().unwrap()))
    }
}
