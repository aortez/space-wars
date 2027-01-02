//! Background record scheduling at $9508, separate from the ordinary enemy stream.
//! This models object lifetimes and pipe requests, not the terrain they draw.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct State {
    pub base: u16,
    pub page: u8,
    pub column: u8,
    pub backloading: u8,
    pub behind: u8,
    pub stream_page: u8,
    pub latch: u8,
    pub cursor: u8,
    pub offsets: [u8; 3],
    pub remaining: [u8; 3],
    pub style: u8,
    pub world: u8,
    pub area: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// $95DA arms a check while decoding the record, before its position test.
    MazeArm,
    /// $98E5 requests the first free ordinary slot. A full pool drops the request.
    Plant { x: u16, y: u8 },
    /// $96F2 removes plants before displaying the warp-zone message.
    ClearPlants,
    /// $9AD3 allocates a spring, falling back to slot five when ordinary slots are full.
    Spring { x: u16, y: u8 },
    /// A non-plant producer whose output is not stepped by this module.
    OtherProducer { handler: u8 },
}

/// The terrain record that draws a pipe, independent of camera rewinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PipeRecord {
    pub address: u16,
    pub x: u16,
    pub y: i16,
}

impl State {
    /// Records for the initial, unrewound layout. Callers still have to observe
    /// an enterable mouth before using one as a navigation target.
    pub fn pipe_records(&self, peek: &impl Fn(u16) -> u8) -> Vec<PipeRecord> {
        let mut page = 0u8;
        let mut pipes = Vec::new();
        for offset in (0..256u16).step_by(2) {
            let address = self.base.wrapping_add(offset);
            let first = peek(address);
            if first == 0xfd {
                break;
            }
            let second = peek(address.wrapping_add(1));
            page = page.wrapping_add(u8::from(second & 0x80 != 0));
            if first & 15 == 13 && second & 0x40 == 0 {
                page = second & 31;
            } else if matches!(handler(first, second), Some(0 | 7)) {
                pipes.push(PipeRecord {
                    address,
                    x: (u16::from(page) << 8) | (u16::from(first >> 4) << 4) | 8,
                    y: i16::from(first & 15) * 16,
                });
            }
        }
        pipes
    }

    /// After the first column is painted, its slot retains the record and zero
    /// columns remaining until the second column is painted. Reading every frame
    /// captures this provenance even when the engine replays a stream after a loop.
    pub fn painted_pipes(&self, peek: &impl Fn(u16) -> u8) -> Vec<PipeRecord> {
        (0..3)
            .filter_map(|slot| {
                let address = self.base.wrapping_add(u16::from(self.offsets[slot]));
                let first = peek(address);
                let second = peek(address.wrapping_add(1));
                (self.remaining[slot] == 0
                    && self.column == first >> 4
                    && matches!(handler(first, second), Some(0 | 7)))
                .then_some(PipeRecord {
                    address,
                    x: (u16::from(self.page) << 8) | (u16::from(self.column) << 4) | 8,
                    y: i16::from(first & 15) * 16,
                })
            })
            .collect()
    }

    pub fn read(peek: &impl Fn(u16) -> u8) -> Self {
        Self {
            base: u16::from_le_bytes([peek(0xe7), peek(0xe8)]),
            page: peek(0x725),
            column: peek(0x726),
            backloading: peek(0x728),
            behind: peek(0x729),
            stream_page: peek(0x72a),
            latch: peek(0x72b),
            cursor: peek(0x72c),
            offsets: std::array::from_fn(|i| peek(0x72d + i as u16)),
            remaining: std::array::from_fn(|i| peek(0x730 + i as u16)),
            style: peek(0x733),
            world: peek(0x75f),
            area: peek(0x760),
        }
    }

    /// Task zero/four advances the head after the two drawing tasks.
    pub fn next_column(&mut self) {
        self.column = self.column.wrapping_add(1) & 15;
        if self.column == 0 {
            self.page = self.page.wrapping_add(1);
        }
    }

    fn consume(&mut self) {
        self.cursor = self.cursor.wrapping_add(2);
        self.latch = 0;
    }

    /// $93FC walks once before filling the background during an area backload,
    /// and always walks again after that fill.
    pub fn parse_column(&mut self, peek: &impl Fn(u16) -> u8) -> Vec<Event> {
        let mut events = if self.backloading != 0 {
            self.parse(peek)
        } else {
            Vec::new()
        };
        events.extend(self.parse(peek));
        events
    }

    /// The three slots run in descending order. A stale page can require another
    /// pass over all three; the final slot's behind flag decides that retry.
    pub fn parse(&mut self, peek: &impl Fn(u16) -> u8) -> Vec<Event> {
        let mut events = Vec::new();
        // A byte cursor can name at most 128 records. Malformed streams must not
        // turn a speculative search into an infinite loop.
        for _ in 0..256 {
            let mut slot = 2usize;
            loop {
                self.behind = 0;
                let first = peek(self.base.wrapping_add(u16::from(self.cursor)));
                let second = peek(
                    self.base
                        .wrapping_add(u16::from(self.cursor.wrapping_add(1))),
                );
                let active = self.remaining[slot] & 0x80 == 0;
                let mut dispatch = true;
                if first != 0xfd && !active {
                    if second & 0x80 != 0 && self.latch == 0 {
                        self.latch = self.latch.wrapping_add(1);
                        self.stream_page = self.stream_page.wrapping_add(1);
                    }
                    if first & 15 == 13 && second & 0x40 == 0 && self.latch == 0 {
                        self.stream_page = second & 31;
                        self.latch = self.latch.wrapping_add(1);
                        self.consume();
                        dispatch = false;
                    } else if !(first & 15 == 14 && self.backloading != 0)
                        && self.stream_page < self.page
                    {
                        self.behind = self.behind.wrapping_add(1);
                        self.consume();
                        dispatch = false;
                    }
                }
                if dispatch {
                    let offset = if active {
                        self.offsets[slot]
                    } else {
                        self.cursor
                    };
                    let first = peek(self.base.wrapping_add(u16::from(offset)));
                    let second = peek(self.base.wrapping_add(u16::from(offset.wrapping_add(1))));
                    if let Some(handler) = handler(first, second) {
                        if handler == 45 {
                            events.push(Event::MazeArm);
                        }
                        let ready = if active {
                            true
                        } else if self.stream_page != self.page {
                            first & 15 == 14 && self.backloading != 0
                        } else if self.backloading != 0 {
                            self.backloading = 0;
                            self.behind = 0;
                            // $9643 also selects slot zero for the loop's tail.
                            slot = 0;
                            false
                        } else {
                            first >> 4 == self.column
                        };
                        if ready {
                            if !active {
                                self.offsets[slot] = self.cursor;
                                self.consume();
                            }
                            self.draw(slot, handler, first & 15, second & 15, &mut events);
                        }
                    }
                }
                if self.remaining[slot] & 0x80 == 0 {
                    self.remaining[slot] = self.remaining[slot].wrapping_sub(1);
                }
                if slot == 0 {
                    break;
                }
                slot -= 1;
            }
            if self.behind == 0 && self.backloading == 0 {
                return events;
            }
        }
        // A legitimate level must terminate or reach its current page.
        panic!("background stream did not reach its drawing head: {self:?}");
    }

    fn draw(&mut self, slot: usize, handler: u8, row: u8, size: u8, events: &mut Vec<Event>) {
        let length = match handler {
            0 | 7 => Some(1),
            1 if self.style < 2 => Some(size),
            2..=4 | 8..=15 | 19 => Some(size),
            18 => Some(4),
            20 | 34 => Some(3),
            38 => Some(12),
            _ => None,
        };
        if self.remaining[slot] & 0x80 != 0
            && let Some(length) = length
        {
            self.remaining[slot] = length;
        }
        match handler {
            0 | 7 if self.remaining[slot] != 0 && self.world | self.area != 0 => {
                events.push(Event::Plant {
                    x: (u16::from(self.page) << 8) | (u16::from(self.column) << 4) | 8,
                    y: row.wrapping_mul(16).wrapping_add(32),
                });
            }
            39 => events.push(Event::ClearPlants),
            1 if self.style == 2 => events.push(Event::OtherProducer { handler }),
            18 if self.page != 0 && self.remaining[slot] == 2 => {
                events.push(Event::OtherProducer { handler });
            }
            33 => events.push(Event::Spring {
                x: (u16::from(self.page) << 8) | (u16::from(self.column) << 4),
                y: row.wrapping_mul(16).wrapping_add(32),
            }),
            35 | 42..=44 => events.push(Event::OtherProducer { handler }),
            _ => {}
        }
    }
}

/// $9595..$9664's dispatch index. Page controls and the terminator do not draw.
fn handler(first: u8, second: u8) -> Option<u8> {
    if first == 0xfd {
        return None;
    }
    let row = first & 15;
    Some(match row {
        14 => 46,
        13 if second & 0x40 == 0 => return None,
        13 => 34 + (second & 0x3f),
        12 => 8 + ((second & 0x70) >> 4),
        15 => 16 + ((second & 0x70) >> 4),
        _ if second & 0x70 == 0 => 22 + (second & 15),
        _ if second & 0x78 == 0x78 => 0,
        _ => (second & 0x70) >> 4,
    })
}
