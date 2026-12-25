//! The same shelf supplies on-screen choices, focus order and public controls.
use super::{ArtOptions, MainWindow, Pose, RasterRenderer, Sprite, UiAction, UiControl, image};
use crate::{ArtGroup, ArtShelf};
use slint::{ModelRc, VecModel};

struct Group {
    id: &'static str,
    label: &'static str,
    drawings: &'static [(Sprite, &'static str, &'static str)],
}

const GROUPS: [Group; 5] = [
    Group {
        id: "art.birds",
        label: "Birds",
        drawings: &[
            (Sprite::Duck, "art.duck", "Duck"),
            (Sprite::Crow, "art.crow", "Crow"),
            (Sprite::CrowPeck, "art.crow-peck", "Crow peck"),
            (Sprite::Magpie, "art.magpie", "Magpie"),
            (Sprite::MagpiePeck, "art.magpie-peck", "Magpie peck"),
        ],
    },
    Group {
        id: "art.fish",
        label: "Fish",
        drawings: &[
            (Sprite::NeonTetra, "art.neon-tetra", "Neon tetra"),
            (Sprite::ZebraDanio, "art.zebra-danio", "Zebra danio"),
            (Sprite::Corydoras, "art.corydoras", "Corydoras"),
        ],
    },
    Group {
        id: "art.spider",
        label: "Spider",
        drawings: &[(Sprite::Spider, "art.spider", "Spider")],
    },
    Group {
        id: "art.spaceling",
        label: "Spaceling",
        drawings: &[(Sprite::Spaceling, "art.spaceling", "Spaceling")],
    },
    Group {
        id: "art.sheep",
        label: "Sheep",
        drawings: &[(Sprite::Sheep, "art.sheep", "Sheep")],
    },
];

// Keep the positions in inventory in sync with the rows in clock-art.slint.
pub(super) const ANIMATE: i32 = GROUPS.len() as i32;
pub(super) const MIRROR: i32 = ANIMATE + 1;
pub(super) const ACCESSORY: i32 = ANIMATE + 2;
pub(super) const LIGHT: i32 = ANIMATE + 3;
pub(super) const FOLDER: i32 = LIGHT + 1;
pub(super) const TRY: i32 = FOLDER + 1;
pub(super) const BACK: i32 = FOLDER + 2;
pub(super) const FIRST_TAB: i32 = BACK + 1;

fn accessory(sprite: Sprite) -> &'static str {
    match sprite {
        Sprite::Duck | Sprite::Crow | Sprite::CrowPeck => "Visitor scarf",
        Sprite::Magpie | Sprite::MagpiePeck => "Carry coin",
        Sprite::NeonTetra | Sprite::ZebraDanio | Sprite::Corydoras => "Turn around",
        Sprite::Spider => "Hang on silk",
        Sprite::Spaceling => "Jetpack",
        Sprite::Sheep => "Tuck legs",
    }
}

pub(super) fn load_icons(window: &MainWindow, renderer: &mut RasterRenderer) {
    let icons = GROUPS
        .iter()
        .map(|group| {
            let icon = image(renderer, &group.drawings[0].0.original(), Pose::default());
            // Only built-in templates are used for these icons. The empty
            // corner is the backdrop to clear over the selected tab's tint.
            let mut pixels = icon.to_rgba8().expect("raster preview");
            let backdrop = pixels.as_slice()[0];
            for pixel in pixels.make_mut_slice() {
                if *pixel == backdrop {
                    pixel.a = 0;
                }
            }
            ArtGroup {
                label: group.label.into(),
                icon: slint::Image::from_rgba8(pixels),
            }
        })
        .collect::<Vec<_>>();
    window.set_art_groups(ModelRc::new(VecModel::from(icons)));
}

struct Shelf {
    group: i32,
    tab: i32,
}

impl Shelf {
    fn for_sprite(sprite: Sprite) -> Self {
        for (group, section) in GROUPS.iter().enumerate() {
            if let Some(tab) = section.drawings.iter().position(|d| d.0 == sprite) {
                return Self {
                    group: group as i32,
                    tab: tab as i32,
                };
            }
        }
        unreachable!("each drawing belongs to one group")
    }

    fn tabs(&self) -> &'static [(Sprite, &'static str, &'static str)] {
        let items = GROUPS[self.group as usize].drawings;
        if items.len() == 1 { &[] } else { items }
    }

    fn focus(&self) -> i32 {
        if self.tabs().is_empty() {
            self.group
        } else {
            FIRST_TAB + self.tab
        }
    }
}

pub(super) fn show(window: &MainWindow, sprite: Sprite) -> i32 {
    let shelf = Shelf::for_sprite(sprite);
    let names: Vec<_> = shelf.tabs().iter().map(|item| item.2.into()).collect();
    window.set_art_shelf(ArtShelf {
        section: shelf.group,
        tab: shelf.tab,
        names: ModelRc::new(VecModel::from(names)),
        extra: accessory(sprite).into(),
        pilot: sprite == Sprite::Spaceling,
        uses_template: sprite.uses_template(),
        hint: match sprite {
            Sprite::Spider => "Paint the body and eyes. Clock draws the legs and silk.",
            Sprite::Sheep => "Clock adds the legs and a small bell below the fleece.",
            Sprite::Spaceling => "Paint the helmet and suit. Clock adds limbs and gear.",
            _ => "",
        }
        .into(),
    });
    shelf.focus()
}

pub(super) fn select(window: &MainWindow, options: &mut ArtOptions, id: i32) {
    let old = options.sprite();
    let shelf = Shelf::for_sprite(old);
    let sprite = if id >= FIRST_TAB {
        shelf.tabs()[(id - FIRST_TAB) as usize].0
    } else if id == shelf.group {
        return;
    } else {
        GROUPS[id as usize].drawings[0].0
    };
    if accessory(old) != accessory(sprite) {
        options.accessory = false;
    }
    options.selected = sprite as i32;
    show(window, sprite);
}

pub(crate) fn inventory(window: &MainWindow) -> Vec<UiControl> {
    let options = window.get_art_options();
    let shelf = Shelf::for_sprite(options.sprite());
    let toggle = |id: &str, label: &str, on: bool| {
        UiControl::new(id, label, true).with_value(if on { "On" } else { "Off" })
    };
    let mut controls: Vec<_> = GROUPS
        .iter()
        .enumerate()
        .map(|(i, group)| toggle(group.id, group.label, shelf.group == i as i32))
        .collect();
    let note = window.get_art_visit_note();
    let trial = if note.is_empty() {
        UiControl::new("art.try", "Try in Clock", true)
    } else {
        UiControl::new("art.try", "Resume Clock", true).with_value(note.to_string())
    };
    controls.extend([
        toggle("art.animate", "Animate", options.playing),
        toggle("art.mirror", "Face left", options.mirrored),
        toggle(
            "art.accessory",
            accessory(options.sprite()),
            options.accessory,
        ),
        toggle("art.light", "Light background", options.light),
        UiControl::new("art.folder", "Open PNG folder", true),
        trial,
        UiControl::new("art.back", "Back", true),
    ]);
    controls.extend(
        shelf
            .tabs()
            .iter()
            .map(|&(sprite, id, label)| toggle(id, label, sprite == options.sprite())),
    );
    if options.sprite() == Sprite::Spaceling {
        controls.push(toggle(
            "art.follow",
            "Follow pilot in Clock",
            options.follow,
        ));
    }
    controls
}

pub(crate) fn activate(window: &MainWindow, id: &str) -> bool {
    let Some(i) = inventory(window)
        .iter()
        .position(|control| control.id == id)
    else {
        return false;
    };
    window.invoke_art_command(i as i32);
    true
}

pub(crate) fn handle_action(window: &MainWindow, action: UiAction) {
    let i = window.get_art_focus();
    let shelf = Shelf::for_sprite(window.get_art_options().sprite());
    let pilot = window.get_art_options().sprite() == Sprite::Spaceling;
    let next_row = if pilot {
        FIRST_TAB
    } else if shelf.tabs().is_empty() {
        ANIMATE
    } else {
        shelf.focus()
    };
    let (first, count, above, below) = match i {
        ANIMATE..=LIGHT => (
            ANIMATE,
            4,
            if pilot { FIRST_TAB } else { shelf.focus() },
            FOLDER + (i - ANIMATE).min(2),
        ),
        FOLDER..=BACK => (FOLDER, 3, ANIMATE + (i - FOLDER), shelf.group),
        0..ANIMATE => (0, ANIMATE, FOLDER + i.min(2), next_row),
        _ => (
            FIRST_TAB,
            shelf.tabs().len().max(1) as i32,
            shelf.group,
            ANIMATE + (i - FIRST_TAB).min(3),
        ),
    };
    let next = match action {
        UiAction::Up => above,
        UiAction::Down => below,
        UiAction::Left => first + (i - first - 1).rem_euclid(count),
        UiAction::Right => first + (i - first + 1).rem_euclid(count),
        UiAction::Confirm => return window.invoke_art_command(i),
        UiAction::Start => return window.invoke_art_command(TRY),
        UiAction::Back | UiAction::Controls => return window.invoke_art_command(BACK),
    };
    window.set_art_focus(next);
}
