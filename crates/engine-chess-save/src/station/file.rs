use super::*;
use std::io::{self, Read};
use std::path::Path;

pub const FILE_NAME: &str = "chess-station-game.json";
// A legal history has fewer than 18,000 actions, each under 200 bytes.
const MAX_BYTES: usize = 4 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u32,
    terms: Terms,
    local: Side,
    opponent: String,
    history: Vec<Entry>,
    tip: Tip,
    partial_ms: u64,
    pending: bool,
    resigning: bool,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_owned())
}

impl Match {
    pub fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(&Document {
            version: 1,
            terms: self.terms,
            local: self.local,
            opponent: self.opponent.clone(),
            history: self.history.clone(),
            tip: self.tip,
            partial_ms: self.partial_ms,
            pending: self.pending,
            resigning: self.resigning,
        })
        .expect("station chess records serialize")
    }

    pub fn decode(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > MAX_BYTES {
            return Err(invalid("Station game too large"));
        }
        let doc: Document = serde_json::from_slice(bytes)?;
        if doc.version != 1 || doc.history.len() > 18000 {
            return Err(invalid("Unsupported station game"));
        }
        let mut m = Self::new(doc.terms, doc.local, doc.opponent).map_err(invalid)?;
        for entry in &doc.history {
            m.apply(entry).map_err(invalid)?;
        }
        if m.tip != doc.tip || (doc.pending && m.last_writer() != Some(m.local)) {
            return Err(invalid("Inconsistent station game"));
        }
        m.pending = doc.pending;
        if doc.resigning {
            m.request_resignation().map_err(invalid)?;
        }
        m.hold(doc.partial_ms).map_err(invalid)?;
        Ok(m)
    }

    pub fn load(dir: &Path) -> io::Result<Option<Self>> {
        let mut bytes = Vec::new();
        match std::fs::File::open(dir.join(FILE_NAME)) {
            Ok(file) => file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        Self::decode(&bytes).map(Some)
    }

    /// Write before publishing this candidate or sending a turn or receipt.
    pub fn save(&self, dir: &Path) -> io::Result<()> {
        crate::slot::replace_file(&dir.join(FILE_NAME), FILE_NAME, &self.encode())
    }
}
