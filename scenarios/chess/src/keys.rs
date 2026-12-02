//! The buttons, and the presses they make. The client says every tick which
//! buttons are held, and [`Keys`] turns that into presses: a button presses
//! once as it goes down, and a direction held down presses again after
//! [`REPEAT_DELAY`], and then every [`REPEAT_INTERVAL`], until it is let go.

use std::time::Duration;

use crate::layout::Toward;

/// How long a direction is held before it presses again, and how often it
/// presses after that while it is held.
pub const REPEAT_DELAY: Duration = Duration::from_millis(350);
pub const REPEAT_INTERVAL: Duration = Duration::from_millis(120);

/// The order in which buttons that go down together act.
const ORDER: [Button; 6] = [
    Button::Back,
    Button::Up,
    Button::Down,
    Button::Left,
    Button::Right,
    Button::Confirm,
];

/// A button of the controls. Keyboards and controllers map their own keys
/// and buttons onto these.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Button {
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Back,
}

impl Button {
    pub const ALL: [Self; 6] = [
        Self::Up,
        Self::Down,
        Self::Left,
        Self::Right,
        Self::Confirm,
        Self::Back,
    ];

    /// The way a direction moves the cursor on the screen.
    pub const fn toward(self) -> Option<Toward> {
        match self {
            Self::Up => Some(Toward::Up),
            Self::Down => Some(Toward::Down),
            Self::Left => Some(Toward::Left),
            Self::Right => Some(Toward::Right),
            Self::Confirm | Self::Back => None,
        }
    }

    pub(crate) const fn index(self) -> u8 {
        self as u8
    }

    pub(crate) fn from_index(index: u8) -> Option<Self> {
        Self::ALL.get(usize::from(index)).copied()
    }

    const fn bit(self) -> u8 {
        1 << self.index()
    }
}

/// Buttons held at once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Buttons(u8);

impl Buttons {
    pub const NONE: Self = Self(0);
    pub const ALL: Self = Self((1 << Button::ALL.len()) - 1);

    pub fn of(buttons: &[Button]) -> Self {
        buttons
            .iter()
            .fold(Self::NONE, |held, &button| held.with(button))
    }

    pub const fn with(self, button: Button) -> Self {
        Self(self.0 | button.bit())
    }

    pub const fn contains(self, button: Button) -> bool {
        self.0 & button.bit() != 0
    }

    /// The buttons held here and in `other`.
    pub const fn and(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// The buttons held here and not in `other`.
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Each button here, in the order that buttons going down together act:
    /// Back, the directions, then Confirm.
    pub fn iter(self) -> impl Iterator<Item = Button> {
        ORDER
            .into_iter()
            .filter(move |&button| self.contains(button))
    }

    /// The buttons that `bits` stand for, or `None` if any bit stands for no
    /// button.
    pub const fn from_bits(bits: u8) -> Option<Self> {
        if bits & !Self::ALL.0 == 0 {
            Some(Self(bits))
        } else {
            None
        }
    }
}

/// A direction held down, which presses again after a while.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Repeat {
    button: Button,
    held_for: Duration,
    next: Duration,
}

/// The buttons held, and the direction that presses again while it is held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Keys {
    /// The buttons held as of the last hold. A button presses only as it
    /// goes down, so one held as a choice opens or closes acts again only
    /// once it is let go and pressed again.
    held: Buttons,
    /// Buttons that may have gone down while the keys could not see them,
    /// as during an interruption. They press only once let go.
    blocked: Buttons,
    repeat: Option<Repeat>,
}

impl Keys {
    /// Keys that have seen nothing yet: every button held as they start must
    /// be let go before it presses.
    pub(crate) fn new() -> Self {
        Self {
            held: Buttons::NONE,
            blocked: Buttons::ALL,
            repeat: None,
        }
    }

    /// Takes the buttons held now, and returns those that went down since.
    /// The last direction to go down presses again while it is held.
    pub(crate) fn hold(&mut self, held: Buttons) -> Buttons {
        let pressed = held.without(self.held).without(self.blocked);
        self.blocked = self.blocked.and(held);
        self.held = held;
        if self
            .repeat
            .is_some_and(|repeat| !held.contains(repeat.button))
        {
            self.repeat = None;
        }
        if let Some(button) = pressed
            .iter()
            .filter(|button| button.toward().is_some())
            .last()
        {
            self.repeat = Some(Repeat {
                button,
                held_for: Duration::ZERO,
                next: REPEAT_DELAY,
            });
        }
        pressed
    }

    /// Lets `elapsed` pass, and returns the direction held down if it
    /// presses again now.
    pub(crate) fn tick(&mut self, elapsed: Duration) -> Option<Button> {
        let repeat = self.repeat.as_mut()?;
        repeat.held_for += elapsed;
        if repeat.held_for < repeat.next {
            return None;
        }
        repeat.next += REPEAT_INTERVAL;
        if repeat.next <= repeat.held_for {
            // A late tick presses once, not for every press it missed, so
            // the cursor never jumps across the screen.
            repeat.next = repeat.held_for + REPEAT_INTERVAL;
        }
        Some(repeat.button)
    }

    /// Takes an interruption, such as a pause or the window losing focus:
    /// whatever is held now must be let go before it presses.
    pub(crate) fn interrupt(&mut self) {
        self.blocked = Buttons::ALL;
        self.repeat = None;
    }

    /// Takes over from `other`, which has seen the buttons until now, as
    /// when the menu opens or closes. Whatever `other` saw held, or could
    /// not see, must be let go before it presses here, and no direction
    /// presses again until it goes down here.
    pub(crate) fn take_over(&mut self, other: &Self) {
        self.held = other.held;
        self.blocked = other.blocked;
        self.repeat = None;
    }

    /// Stops the direction held from pressing again, as when a choice opens
    /// or closes, so that it does not run on into the choice or out of it.
    pub(crate) fn stop_repeat(&mut self) {
        self.repeat = None;
    }
}
