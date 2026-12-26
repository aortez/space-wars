// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

// cspell:ignore Noto fontconfig

use core::num::NonZeroUsize;
use femtovg::TextContext;
use i_slint_common::sharedfontdb::{self, fontdb};
use i_slint_core::graphics::euclid;
use i_slint_core::graphics::FontRequest;
use i_slint_core::items::{TextHorizontalAlignment, TextOverflow, TextVerticalAlignment, TextWrap};
use i_slint_core::lengths::PointLengths;
use i_slint_core::lengths::{LogicalLength, LogicalSize, ScaleFactor, SizeLengths};
use i_slint_core::{SharedString, SharedVector};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use super::{PhysicalLength, PhysicalPoint, PhysicalSize};

pub const DEFAULT_FONT_SIZE: LogicalLength = LogicalLength::new(12.);

#[derive(Clone, PartialEq, Eq, Hash)]
struct FontCacheKey {
    family: SharedString,
    weight: fontdb::Weight,
    style: fontdb::Style,
    stretch: fontdb::Stretch,
}

#[derive(Clone)]
pub struct Font {
    fonts: SharedVector<femtovg::FontId>,
    pixel_size: PhysicalLength,
    text_context: TextContext,
}

impl Font {
    pub fn init_paint(
        &self,
        letter_spacing: PhysicalLength,
        mut paint: femtovg::Paint,
    ) -> femtovg::Paint {
        paint.set_font(&self.fonts);
        paint.set_font_size(self.pixel_size.get());
        paint.set_text_baseline(femtovg::Baseline::Top);
        paint.set_letter_spacing(letter_spacing.get());
        paint
    }

    pub fn text_size(
        &self,
        letter_spacing: PhysicalLength,
        text: &str,
        max_width: Option<PhysicalLength>,
    ) -> PhysicalSize {
        let paint = self.init_paint(letter_spacing, femtovg::Paint::default());
        let font_metrics = self.text_context.measure_font(&paint).unwrap();
        let mut lines = 0;
        let mut width = 0.;
        let mut start = 0;
        if let Some(max_width) = max_width {
            while start < text.len() {
                let max_line_index = text[start..].find('\n').map_or(text.len(), |i| i + 1 + start);
                let index = self
                    .text_context
                    .break_text(max_width.get(), &text[start..max_line_index], &paint)
                    .unwrap();
                if index == 0 {
                    break;
                }
                let index = start + index;
                let line_width =
                    self.text_context.measure_text_width(&text[start..index], &paint).unwrap();
                start = index;
                lines += 1;
                width = line_width.max(width);
            }
        } else {
            for line in text.lines() {
                let line_width = self.text_context.measure_text_width(line, &paint).unwrap();
                lines += 1;
                width = line_width.max(width);
            }
        }
        euclid::size2(width, lines as f32 * font_metrics.height())
    }

    pub fn height(&self) -> PhysicalLength {
        let mut paint = femtovg::Paint::default();
        // These are the only two properties measure_font() needs
        paint.set_font(&self.fonts);
        paint.set_font_size(self.pixel_size.get());
        PhysicalLength::new(self.text_context.measure_font(&paint).unwrap().height())
    }
}

pub(crate) fn text_size(
    font_request: &i_slint_core::graphics::FontRequest,
    scale_factor: ScaleFactor,
    text: &str,
    max_width: Option<LogicalLength>,
) -> LogicalSize {
    let font =
        FONT_CACHE.with(|cache| cache.borrow_mut().font(font_request.clone(), scale_factor, text));
    let letter_spacing = font_request.letter_spacing.unwrap_or_default();
    font.text_size(letter_spacing * scale_factor, text, max_width.map(|x| x * scale_factor))
        / scale_factor
}

pub(crate) fn font_metrics(
    font_request: i_slint_core::graphics::FontRequest,
) -> i_slint_core::items::FontMetrics {
    let primary_font = FONT_CACHE.with(|cache| {
        let query = font_request.to_fontdb_query();

        cache.borrow_mut().load_single_font(font_request.family.as_ref(), query)
    });

    let logical_pixel_size = (font_request.pixel_size.unwrap_or(DEFAULT_FONT_SIZE)).get();

    let units_per_em = primary_font.design_font_metrics.units_per_em;

    i_slint_core::items::FontMetrics {
        ascent: primary_font.design_font_metrics.ascent * logical_pixel_size / units_per_em,
        descent: primary_font.design_font_metrics.descent * logical_pixel_size / units_per_em,
        x_height: primary_font.design_font_metrics.x_height * logical_pixel_size / units_per_em,
        cap_height: primary_font.design_font_metrics.cap_height * logical_pixel_size / units_per_em,
    }
}

#[derive(Clone)]
struct LoadedFont {
    femtovg_font_id: femtovg::FontId,
    primary_fonts: SharedVector<femtovg::FontId>,
    fontdb_face_id: fontdb::ID,
    design_font_metrics: i_slint_common::sharedfontdb::DesignFontMetrics,
}

struct SharedFontData(std::sync::Arc<dyn AsRef<[u8]>>);
impl AsRef<[u8]> for SharedFontData {
    fn as_ref(&self) -> &[u8] {
        self.0.as_ref().as_ref()
    }
}

struct GlyphCoverage {
    // Used to express script support for all scripts except Unknown, Common and Inherited
    // For those the detailed glyph_coverage is used instead
    supported_scripts: HashMap<unicode_script::Script, bool>,
    // Especially in characters mapped to the common script, the support varies. For example
    // '✓' and the digit '1' map to Common, but not all fonts providing digits also support the
    // check mark glyph.
    exact_glyph_coverage: HashMap<char, bool>,
    // Fast lookup for ASCII bytes already known to be skipped (control/whitespace)
    // or covered by this font face.
    ascii_covered: [bool; 128],
}

impl Default for GlyphCoverage {
    fn default() -> Self {
        let mut ascii_covered = [false; 128];
        for b in 0..128u8 {
            let ch = b as char;
            if ch.is_control() || ch.is_whitespace() {
                ascii_covered[b as usize] = true;
            }
        }
        Self {
            supported_scripts: HashMap::new(),
            exact_glyph_coverage: HashMap::new(),
            ascii_covered,
        }
    }
}

enum GlyphCoverageCheckResult {
    Incomplete,
    Improved,
    Complete,
}

pub struct FontCache {
    loaded_fonts: HashMap<FontCacheKey, LoadedFont>,
    // for a given fontdb face id, this tells us what we've learned about the script
    // coverage of the font.
    loaded_font_coverage: HashMap<fontdb::ID, GlyphCoverage>,
    pub(crate) text_context: TextContext,
    available_families: HashSet<SharedString>,
}

/// Upper bounds on FemtoVG's per-thread text shaping LRU caches.
///
/// Upstream Slint 1.13 resizes these to 10,000,000 words and 1,000,000 runs.
/// On screens with continuously updating text (such as 60 Hz live training
/// replay captions), each unique shaped run retains several KiB of glyph
/// metrics, allowing the cache to grow to multiple GiB before eviction starts.
/// These bounds stay well above the working set of every screen while capping
/// cache memory to a few megabytes during multi-hour sessions.
const SHAPED_WORDS_CACHE_CAPACITY: usize = 8_192;
const SHAPING_RUN_CACHE_CAPACITY: usize = 2_048;

impl Default for FontCache {
    fn default() -> Self {
        let available_families = sharedfontdb::FONT_DB.with(|db| {
            db.borrow()
                .faces()
                .filter_map(|face_info| {
                    face_info.families.first().map(|(family_name, _)| family_name.as_str().into())
                })
                .collect()
        });

        let text_context = TextContext::default();
        text_context
            .resize_shaped_words_cache(NonZeroUsize::new(SHAPED_WORDS_CACHE_CAPACITY).unwrap());
        text_context
            .resize_shaping_run_cache(NonZeroUsize::new(SHAPING_RUN_CACHE_CAPACITY).unwrap());

        Self {
            loaded_fonts: HashMap::new(),
            loaded_font_coverage: HashMap::new(),
            text_context,
            available_families,
        }
    }
}

thread_local! {
    pub static FONT_CACHE: RefCell<FontCache> = RefCell::new(Default::default())
}

impl FontCache {
    fn load_single_font(
        &mut self,
        family: Option<&SharedString>,
        query: fontdb::Query<'_>,
    ) -> LoadedFont {
        let text_context = self.text_context.clone();
        let cache_key = FontCacheKey {
            family: family.cloned().unwrap_or_default(),
            weight: query.weight,
            style: query.style,
            stretch: query.stretch,
        };

        if let Some(loaded_font) = self.loaded_fonts.get(&cache_key) {
            return loaded_font.clone();
        }

        //let now = std::time::Instant::now();

        let fontdb_face_id = sharedfontdb::FONT_DB.with_borrow(|db| {
            db.query_with_family(query, family.map(|s| s.as_str()))
                .or_else(|| {
                    // If the requested family could not be found, fall back to *some* family that must exist
                    db.query_with_family(query, None)
                })
                .expect("there must be a sans-serif font face registered")
        });

        // Safety: We map font files into memory that - while we never unmap them - may
        // theoretically get corrupted/truncated by another process and then we'll crash
        // and burn. In practice that should not happen though, font files are - at worst -
        // removed by a package manager and they unlink instead of truncate, even when
        // replacing files. Unlinking OTOH is safe and doesn't destroy the file mapping,
        // the backing file becomes an orphan in a special area of the file system. That works
        // on Unixy platforms and on Windows the default file flags prevent the deletion.
        #[cfg(all(not(target_arch = "wasm32"), not(target_os = "nto")))]
        let (shared_data, face_index) = unsafe {
            sharedfontdb::FONT_DB.with_borrow_mut(|db| {
                db.make_mut().make_shared_face_data(fontdb_face_id).expect("unable to mmap font")
            })
        };
        #[cfg(target_arch = "wasm32")]
        let (shared_data, face_index) = crate::sharedfontdb::FONT_DB.with_borrow(|db| {
            db.face_source(fontdb_face_id)
                .map(|(source, face_index)| {
                    (
                        match source {
                            fontdb::Source::Binary(data) => data.clone(),
                            // We feed only Source::Binary into fontdb on wasm
                            #[allow(unreachable_patterns)]
                            _ => unreachable!(),
                        },
                        face_index,
                    )
                })
                .expect("invalid fontdb face id")
        });
        #[cfg(target_os = "nto")]
        let (shared_data, face_index) = crate::sharedfontdb::FONT_DB.with_borrow(|db| {
            db.face_source(fontdb_face_id)
                .map(|(source, face_index)| {
                    (
                        match source {
                            fontdb::Source::Binary(data) => data.clone(),
                            fontdb::Source::File(ref path) => std::sync::Arc::new(
                                std::fs::read(path).ok().expect("unable to read font file"),
                            )
                                as std::sync::Arc<dyn AsRef<[u8]> + Send + Sync>,
                            #[allow(unreachable_patterns)]
                            _ => unreachable!(),
                        },
                        face_index,
                    )
                })
                .expect("invalid fontdb face id")
        });

        let design_font_metrics = {
            let face = ttf_parser::Face::parse(shared_data.as_ref().as_ref(), face_index).unwrap();
            i_slint_common::sharedfontdb::DesignFontMetrics::new(face)
        };

        let femtovg_font_id = text_context
            .add_shared_font_with_index(SharedFontData(shared_data), face_index)
            .unwrap();

        //println!("Loaded {:#?} in {}ms.", request, now.elapsed().as_millis());
        let new_font = LoadedFont {
            femtovg_font_id,
            primary_fonts: SharedVector::from_slice(&[femtovg_font_id]),
            fontdb_face_id,
            design_font_metrics,
        };
        self.loaded_fonts.insert(cache_key, new_font.clone());
        new_font
    }

    pub fn font(
        &mut self,
        font_request: FontRequest,
        scale_factor: ScaleFactor,
        reference_text: &str,
    ) -> Font {
        let pixel_size = font_request.pixel_size.unwrap_or(DEFAULT_FONT_SIZE) * scale_factor;

        let query = font_request.to_fontdb_query();

        let primary_font = self.load_single_font(font_request.family.as_ref(), query);

        // Fast path: if every character in reference_text is already known to be
        // covered by primary_font, skip allocating script/char maps and running
        // fallback resolution.
        if let Some(coverage) = self.loaded_font_coverage.get(&primary_font.fontdb_face_id) {
            let ascii_fast = reference_text
                .bytes()
                .all(|b| b < 128 && coverage.ascii_covered[b as usize]);
            if ascii_fast {
                return Font {
                    fonts: primary_font.primary_fonts,
                    text_context: self.text_context.clone(),
                    pixel_size,
                };
            }
        }

        use unicode_script::{Script, UnicodeScript};
        // map from required script to sample character
        let mut scripts_required: HashMap<unicode_script::Script, char> = Default::default();
        let mut chars_required: HashSet<char> = Default::default();
        for ch in reference_text.chars() {
            if ch.is_control() || ch.is_whitespace() {
                continue;
            }
            let script = ch.script();
            if script == Script::Common || script == Script::Inherited || script == Script::Unknown
            {
                chars_required.insert(ch);
            } else {
                scripts_required.insert(script, ch);
            }
        }

        let mut coverage_result = self.check_and_update_script_coverage(
            &mut scripts_required,
            &mut chars_required,
            primary_font.fontdb_face_id,
        );

        //eprintln!(
        //    "coverage for {} after checking primary font: {:#?}",
        //    reference_text, scripts_required
        //);

        let fallbacks = if !matches!(coverage_result, GlyphCoverageCheckResult::Complete) {
            self.font_fallbacks_for_request(
                font_request.family.as_ref(),
                pixel_size,
                &primary_font,
                reference_text,
            )
        } else {
            Vec::new()
        };

        let fonts = core::iter::once(primary_font.femtovg_font_id)
            .chain(fallbacks.iter().filter_map(|fallback_family| {
                if matches!(coverage_result, GlyphCoverageCheckResult::Complete) {
                    return None;
                }

                let fallback_font = self.load_single_font(Some(fallback_family), query);

                coverage_result = self.check_and_update_script_coverage(
                    &mut scripts_required,
                    &mut chars_required,
                    fallback_font.fontdb_face_id,
                );

                if matches!(
                    coverage_result,
                    GlyphCoverageCheckResult::Improved | GlyphCoverageCheckResult::Complete
                ) {
                    Some(fallback_font.femtovg_font_id)
                } else {
                    None
                }
            }))
            .collect::<SharedVector<_>>();

        Font { fonts, text_context: self.text_context.clone(), pixel_size }
    }

    #[cfg(target_vendor = "apple")]
    fn font_fallbacks_for_request(
        &self,
        _family: Option<&SharedString>,
        _pixel_size: PhysicalLength,
        _primary_font: &LoadedFont,
        _reference_text: &str,
    ) -> Vec<SharedString> {
        let requested_font = match core_text::font::new_from_name(
            &_family.as_ref().map_or_else(|| "", |s| s.as_str()),
            _pixel_size.get() as f64,
        ) {
            Ok(f) => f,
            Err(_) => return vec![],
        };

        core_text::font::cascade_list_for_languages(
            &requested_font,
            &core_foundation::array::CFArray::from_CFTypes(&[]),
        )
        .iter()
        .map(|fallback_descriptor| SharedString::from(fallback_descriptor.family_name()))
        .filter(|family| self.is_known_family(&family))
        .collect::<Vec<_>>()
    }

    #[cfg(target_os = "windows")]
    fn font_fallbacks_for_request(
        &self,
        _family: Option<&SharedString>,
        _pixel_size: PhysicalLength,
        _primary_font: &LoadedFont,
        reference_text: &str,
    ) -> Vec<SharedString> {
        let system_font_fallback = match dwrote::FontFallback::get_system_fallback() {
            Some(fallback) => fallback,
            None => return Vec::new(),
        };
        let font_collection = dwrote::FontCollection::get_system(false);
        let base_family = Some(_family.as_ref().map_or_else(|| "", |s| s.as_str()));

        let reference_text_utf16: Vec<u16> = reference_text.encode_utf16().collect();

        // Hack to implement the minimum interface for direct write. We have yet to provide the correct
        // locale (but return an empty string for now). This struct stores the number of utf-16 characters
        // so that in get_locale_name it can return that the (empty) locale applies all the characters after
        // `text_position`, by returning the count.
        struct TextAnalysisHack(u32);
        impl dwrote::TextAnalysisSourceMethods for TextAnalysisHack {
            fn get_locale_name(&self, text_position: u32) -> (std::borrow::Cow<'_, str>, u32) {
                ("".into(), self.0 - text_position)
            }

            // We should do better on this one, too...
            fn get_paragraph_reading_direction(
                &self,
            ) -> winapi::um::dwrite::DWRITE_READING_DIRECTION {
                winapi::um::dwrite::DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
            }
        }

        let text_analysis_source = dwrote::TextAnalysisSource::from_text_and_number_subst(
            Box::new(TextAnalysisHack(reference_text_utf16.len() as u32)),
            std::borrow::Cow::Borrowed(&reference_text_utf16),
            dwrote::NumberSubstitution::new(
                winapi::um::dwrite::DWRITE_NUMBER_SUBSTITUTION_METHOD_NONE,
                "",
                true,
            ),
        );

        let mut fallback_fonts = Vec::new();

        let mut utf16_pos = 0;

        while utf16_pos < reference_text_utf16.len() {
            let fallback_result = system_font_fallback.map_characters(
                &text_analysis_source,
                utf16_pos as u32,
                (reference_text_utf16.len() - utf16_pos) as u32,
                &font_collection,
                base_family,
                dwrote::FontWeight::Regular,
                dwrote::FontStyle::Normal,
                dwrote::FontStretch::Normal,
            );

            if let Some(fallback_font) = fallback_result.mapped_font {
                let family: SharedString = fallback_font.family_name().into();
                if self.is_known_family(&family) {
                    fallback_fonts.push(family)
                }
            } else {
                break;
            }

            utf16_pos += fallback_result.mapped_length;
        }

        fallback_fonts
    }

    #[cfg(not(any(
        target_family = "windows",
        target_vendor = "apple",
        target_arch = "wasm32",
        target_os = "android",
        target_os = "nto",
    )))]
    fn font_fallbacks_for_request(
        &self,
        _family: Option<&SharedString>,
        _pixel_size: PhysicalLength,
        _primary_font: &LoadedFont,
        _reference_text: &str,
    ) -> Vec<SharedString> {
        sharedfontdb::FONT_DB.with(|db| {
            db.borrow()
                .fontconfig_fallback_families
                .iter()
                .filter(|&family_name| self.is_known_family(family_name))
                .map(|family_name| family_name.into())
                .collect()
        })
    }

    #[cfg(any(target_arch = "wasm32", target_os = "android"))]
    fn font_fallbacks_for_request(
        &self,
        _family: Option<&SharedString>,
        _pixel_size: PhysicalLength,
        _primary_font: &LoadedFont,
        _reference_text: &str,
    ) -> Vec<SharedString> {
        [SharedString::from("DejaVu Sans")]
            .iter()
            .filter(|family_name| self.is_known_family(&family_name))
            .cloned()
            .collect()
    }

    #[cfg(target_os = "nto")]
    fn font_fallbacks_for_request(
        &self,
        _family: Option<&SharedString>,
        _pixel_size: PhysicalLength,
        _primary_font: &LoadedFont,
        _reference_text: &str,
    ) -> Vec<SharedString> {
        [SharedString::from("Noto Sans")]
            .iter()
            .filter(|family_name| self.is_known_family(&family_name))
            .cloned()
            .collect()
    }

    fn is_known_family(&self, family: &str) -> bool {
        self.available_families.contains(family)
    }

    // From the set of script without coverage, remove all entries that are known to be covered by
    // the given face_id. Any yet unknown script coverage for the face_id is updated (hence
    // mutable self).
    fn check_and_update_script_coverage(
        &mut self,
        scripts_without_coverage: &mut HashMap<unicode_script::Script, char>,
        chars_without_coverage: &mut HashSet<char>,
        face_id: fontdb::ID,
    ) -> GlyphCoverageCheckResult {
        //eprintln!("required scripts {:#?}", required_scripts);
        let coverage = self.loaded_font_coverage.entry(face_id).or_default();

        let mut scripts_that_need_checking = Vec::new();
        let mut chars_that_need_checking = Vec::new();

        let old_uncovered_scripts_count = scripts_without_coverage.len();
        let old_uncovered_chars_count = chars_without_coverage.len();

        scripts_without_coverage.retain(|script, sample| {
            coverage.supported_scripts.get(script).map_or_else(
                || {
                    scripts_that_need_checking.push((*script, *sample));
                    true // this may or may not be supported, so keep it in scripts_without_coverage
                },
                |has_coverage| !has_coverage,
            )
        });

        chars_without_coverage.retain(|ch| {
            coverage.exact_glyph_coverage.get(ch).map_or_else(
                || {
                    chars_that_need_checking.push(*ch);
                    true // this may or may not be supported, so keep it in chars_without_coverage
                },
                |has_coverage| !has_coverage,
            )
        });

        if !scripts_that_need_checking.is_empty() || !chars_that_need_checking.is_empty() {
            sharedfontdb::FONT_DB.with(|db| {
                db.borrow().with_face_data(face_id, |face_data, face_index| {
                    let face = ttf_parser::Face::parse(face_data, face_index).unwrap();

                    for (unchecked_script, sample_char) in scripts_that_need_checking {
                        let glyph_coverage = face.glyph_index(sample_char).is_some();
                        coverage.supported_scripts.insert(unchecked_script, glyph_coverage);

                        if glyph_coverage {
                            if unchecked_script == unicode_script::Script::Latin {
                                for b in b'A'..=b'Z' {
                                    coverage.ascii_covered[b as usize] = true;
                                }
                                for b in b'a'..=b'z' {
                                    coverage.ascii_covered[b as usize] = true;
                                }
                            }
                            scripts_without_coverage.remove(&unchecked_script);
                        }
                    }

                    for unchecked_char in chars_that_need_checking {
                        let glyph_coverage = face.glyph_index(unchecked_char).is_some();
                        coverage.exact_glyph_coverage.insert(unchecked_char, glyph_coverage);

                        if glyph_coverage {
                            if (unchecked_char as u32) < 128 {
                                coverage.ascii_covered[unchecked_char as usize] = true;
                            }
                            chars_without_coverage.remove(&unchecked_char);
                        }
                    }
                });
            })
        }

        let remaining_required_script_coverage = scripts_without_coverage.len();
        let remaining_required_char_coverage = chars_without_coverage.len();

        if scripts_without_coverage.is_empty() && chars_without_coverage.is_empty() {
            GlyphCoverageCheckResult::Complete
        } else if remaining_required_script_coverage < old_uncovered_scripts_count
            || remaining_required_char_coverage < old_uncovered_chars_count
        {
            GlyphCoverageCheckResult::Improved
        } else {
            GlyphCoverageCheckResult::Incomplete
        }
    }
}

fn layout_text_height(
    string: &str,
    text_context: &TextContext,
    font_height: PhysicalLength,
    max_width: PhysicalLength,
    max_height: PhysicalLength,
    wrap: bool,
    elide: bool,
    single_line: bool,
    paint: &femtovg::Paint,
) -> PhysicalLength {
    if single_line {
        return font_height;
    }
    let lines = if wrap {
        let mut lines = 0usize;
        let mut start = 0;
        while start < string.len() {
            let max_line_index = string[start..].find('\n').map_or(string.len(), |i| i + 1 + start);
            let index =
                text_context.break_text(max_width.get(), &string[start..max_line_index], paint).unwrap();
            if index == 0 {
                break;
            }
            start += index;
            lines += 1;
        }
        lines
    } else {
        string.lines().count()
    };
    let text_height = PhysicalLength::new(lines as f32 * font_height.get());
    if elide && text_height > max_height {
        // The height of the text is used for vertical alignment below.
        // If the full text doesn't fit into max_height and eliding is
        // enabled, calculate the height of the max number of lines that
        // fit to ensure correct vertical alignment when elided.
        let max_lines = (max_height.get() / font_height.get()).floor();
        font_height * max_lines
    } else {
        text_height
    }
}

fn layout_text_lines_impl<const NEED_METRICS: bool>(
    string: &str,
    max_size: PhysicalSize,
    (horizontal_alignment, vertical_alignment): (TextHorizontalAlignment, TextVerticalAlignment),
    wrap: TextWrap,
    overflow: TextOverflow,
    single_line: bool,
    paint: &femtovg::Paint,
    mut on_line: impl FnMut(&str, PhysicalPoint, usize, Option<&femtovg::TextMetrics>),
) -> PhysicalLength {
    let wrap = wrap != TextWrap::NoWrap;
    let elide = overflow == TextOverflow::Elide;

    let max_width = max_size.width_length();
    let max_height = max_size.height_length();

    let text_context = FONT_CACHE.with(|cache| cache.borrow().text_context.clone());
    let font_metrics = text_context.measure_font(paint).unwrap();
    let font_height = PhysicalLength::new(font_metrics.height());

    let text_height = || {
        layout_text_height(
            string,
            &text_context,
            font_height,
            max_width,
            max_height,
            wrap,
            elide,
            single_line,
            paint,
        )
    };

    let mut process_line =
        |text_span: &str,
         y: PhysicalLength,
         start: usize,
         line_width: f32,
         line_metrics: Option<&femtovg::TextMetrics>| {
            let x = match horizontal_alignment {
                TextHorizontalAlignment::Left => PhysicalLength::default(),
                TextHorizontalAlignment::Center => {
                    max_width / 2. - max_width.min(PhysicalLength::new(line_width)) / 2.
                }
                TextHorizontalAlignment::Right => {
                    max_width - max_width.min(PhysicalLength::new(line_width))
                }
            };
            on_line(text_span, PhysicalPoint::from_lengths(x, y), start, line_metrics);
        };

    let baseline_y = match vertical_alignment {
        TextVerticalAlignment::Top => PhysicalLength::default(),
        TextVerticalAlignment::Center => max_height / 2. - text_height() / 2.,
        TextVerticalAlignment::Bottom => max_height - text_height(),
    };
    let mut y = baseline_y;
    let mut start = 0;
    'lines: while start < string.len() && y + font_height <= max_height {
        if wrap && (!elide || y + font_height * 2. <= max_height) {
            let max_line_index = string[start..].find('\n').map_or(string.len(), |i| i + 1 + start);
            let index = text_context
                .break_text(max_width.get(), &string[start..max_line_index], paint)
                .unwrap();
            if index == 0 {
                // FIXME the word is too big to be shown, but we should still break, ideally.
                break;
            }
            let index = start + index;
            let line = string[start..index].trim_end_matches('\n');
            if NEED_METRICS {
                let text_metrics = text_context.measure_text(0., 0., line, paint).unwrap();
                process_line(line, y, start, text_metrics.width(), Some(&text_metrics));
            } else {
                let line_width = if horizontal_alignment == TextHorizontalAlignment::Left {
                    0.0
                } else {
                    text_context.measure_text_width(line, paint).unwrap()
                };
                process_line(line, y, start, line_width, None);
            }
            y += font_height;
            start = index;
        } else {
            let index = if single_line {
                string.len()
            } else {
                string[start..].find('\n').map_or(string.len(), |i| start + i)
            };
            let line = &string[start..index];
            let mut text_metrics = if NEED_METRICS {
                Some(text_context.measure_text(0., 0., line, paint).unwrap())
            } else {
                None
            };
            let line_width = match &text_metrics {
                Some(metrics) => metrics.width(),
                None => text_context.measure_text_width(line, paint).unwrap(),
            };
            let elide_last_line =
                elide && index < string.len() && y + font_height * 2. > max_height;
            if line_width > max_width.get() || elide_last_line {
                let metrics = text_metrics
                    .get_or_insert_with(|| text_context.measure_text(0., 0., line, paint).unwrap());
                let w = max_width
                    - if elide {
                        PhysicalLength::new(
                            text_context.measure_text_width("…", paint).unwrap(),
                        )
                    } else {
                        PhysicalLength::default()
                    };
                let mut current_x = 0.;
                for glyph in &metrics.glyphs {
                    current_x += glyph.advance_x;
                    if current_x >= w.get() {
                        let txt = &line[..glyph.byte_index];
                        let pass_metrics = NEED_METRICS.then_some(&*metrics);
                        if elide {
                            let elided = format!("{txt}…");
                            process_line(&elided, y, start, metrics.width(), pass_metrics);
                        } else {
                            process_line(txt, y, start, metrics.width(), pass_metrics);
                        }
                        y += font_height;
                        start = index + 1;
                        continue 'lines;
                    }
                }
                if elide_last_line {
                    let elided = format!("{}…", line.strip_suffix('\n').unwrap_or(line));
                    process_line(
                        &elided,
                        y,
                        start,
                        metrics.width(),
                        NEED_METRICS.then_some(&*metrics),
                    );
                    y += font_height;
                    start = index + 1;
                    continue 'lines;
                }
            }
            process_line(
                line,
                y,
                start,
                line_width,
                NEED_METRICS.then(|| text_metrics.as_ref().unwrap()),
            );
            y += font_height;
            start = index + 1;
        }
    }
    y
}

/// Layout the given string in lines for drawing, avoiding full glyph-vector
/// cloning and layout when only line breaks and widths are needed.
pub(crate) fn layout_text_lines_for_draw(
    string: &str,
    max_size: PhysicalSize,
    alignments: (TextHorizontalAlignment, TextVerticalAlignment),
    wrap: TextWrap,
    overflow: TextOverflow,
    paint: &femtovg::Paint,
    mut draw_line: impl FnMut(&str, PhysicalPoint),
) {
    layout_text_lines_impl::<false>(
        string,
        max_size,
        alignments,
        wrap,
        overflow,
        false,
        paint,
        |text_span, pos, _, _| draw_line(text_span, pos),
    );
}

/// Layout the given string in lines, and call the `layout_line` callback with the line to draw at position y.
/// The signature of the `layout_line` function is: `(text, pos, start_index, line_metrics)`.
/// start index is the starting byte of the text in the string.
/// Returns the coordinates of the cursor, if a cursor byte offset was provided.
pub(crate) fn layout_text_lines(
    string: &str,
    _font: &Font,
    max_size: PhysicalSize,
    (horizontal_alignment, vertical_alignment): (TextHorizontalAlignment, TextVerticalAlignment),
    wrap: TextWrap,
    overflow: TextOverflow,
    single_line: bool,
    cursor_byte_offset: Option<usize>,
    paint: &femtovg::Paint,
    mut layout_line: impl FnMut(&str, PhysicalPoint, usize, &femtovg::TextMetrics),
) -> Option<PhysicalPoint> {
    let mut cursor_point: Option<PhysicalPoint> = None;
    let y = layout_text_lines_impl::<true>(
        string,
        max_size,
        (horizontal_alignment, vertical_alignment),
        wrap,
        overflow,
        single_line,
        paint,
        |text_span, line_pos, start, line_metrics| {
            let line_metrics = line_metrics.unwrap();
            layout_line(text_span, line_pos, start, line_metrics);

            if let Some(cursor_byte_offset) = cursor_byte_offset {
                let text_span_range = start..=(start + text_span.len());
                if text_span_range.contains(&cursor_byte_offset) {
                    let cursor_x = PhysicalLength::new(
                        line_metrics
                            .glyphs
                            .iter()
                            .find_map(|glyph| {
                                if glyph.byte_index == (cursor_byte_offset - start) {
                                    Some(glyph.x)
                                } else {
                                    None
                                }
                            })
                            .unwrap_or_else(|| line_metrics.width()),
                    );
                    cursor_point = Some(PhysicalPoint::from_lengths(
                        line_pos.x_length() + cursor_x,
                        line_pos.y_length(),
                    ));
                }
            }
        },
    );

    cursor_point.or_else(|| {
        cursor_byte_offset.map(|_| {
            let x = match horizontal_alignment {
                TextHorizontalAlignment::Left => PhysicalLength::default(),
                TextHorizontalAlignment::Center => max_size.width_length() / 2.,
                TextHorizontalAlignment::Right => max_size.width_length(),
            };
            PhysicalPoint::from_lengths(x, y)
        })
    })
}

#[cfg(test)]
mod layout_draw_tests {
    use super::*;

    #[test]
    fn layout_text_lines_for_draw_matches_layout_text_lines() {
        let font_id = FONT_CACHE.with(|cache| {
            let tc = cache.borrow().text_context.clone();
            tc.add_font_mem(include_bytes!("../../scenarios/clock/fonts/DejaVuSans.ttf"))
                .unwrap()
        });
        let font = FONT_CACHE.with(|cache| Font {
            fonts: SharedVector::from_slice(&[font_id]),
            pixel_size: PhysicalLength::new(16.0),
            text_context: cache.borrow().text_context.clone(),
        });
        let paint = font.init_paint(PhysicalLength::default(), femtovg::Paint::default());
        let max_size = PhysicalSize::new(90.0, 48.0);
        let texts = [
            "",
            "P1 100%",
            "Short line\nSecond line",
            "Long HUD status string that should wrap or elide across narrow bounds",
            "Line one\nLine two\nLine three\nLine four",
        ];
        for text in texts {
            for h in [
                TextHorizontalAlignment::Left,
                TextHorizontalAlignment::Center,
                TextHorizontalAlignment::Right,
            ] {
                for v in [
                    TextVerticalAlignment::Top,
                    TextVerticalAlignment::Center,
                    TextVerticalAlignment::Bottom,
                ] {
                    for wrap in [TextWrap::NoWrap, TextWrap::WordWrap] {
                        for overflow in [TextOverflow::Clip, TextOverflow::Elide] {
                            let mut expected = Vec::new();
                            layout_text_lines(
                                text,
                                &font,
                                max_size,
                                (h, v),
                                wrap,
                                overflow,
                                false,
                                None,
                                &paint,
                                |span, pos, _, _| {
                                    expected.push((span.to_owned(), pos.x.to_bits(), pos.y.to_bits()));
                                },
                            );
                            let mut actual = Vec::new();
                            layout_text_lines_for_draw(
                                text,
                                max_size,
                                (h, v),
                                wrap,
                                overflow,
                                &paint,
                                |span, pos| {
                                    actual.push((span.to_owned(), pos.x.to_bits(), pos.y.to_bits()));
                                },
                            );
                            assert_eq!(
                                actual, expected,
                                "mismatch for text={text:?} h={h:?} v={v:?} wrap={wrap:?} overflow={overflow:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn shaping_caches_use_bounded_capacities_across_dynamic_strings() {
        assert!(SHAPING_RUN_CACHE_CAPACITY >= 1_024);
        assert!(SHAPING_RUN_CACHE_CAPACITY <= 4_096);
        assert!(SHAPED_WORDS_CACHE_CAPACITY >= 4_096);
        assert!(SHAPED_WORDS_CACHE_CAPACITY <= 16_384);

        let font_id = FONT_CACHE.with(|cache| {
            let tc = cache.borrow().text_context.clone();
            tc.add_font_mem(include_bytes!("../../scenarios/clock/fonts/DejaVuSans.ttf"))
                .unwrap()
        });
        let font = FONT_CACHE.with(|cache| Font {
            fonts: SharedVector::from_slice(&[font_id]),
            pixel_size: PhysicalLength::new(12.0),
            text_context: cache.borrow().text_context.clone(),
        });
        let paint = font.init_paint(PhysicalLength::default(), femtovg::Paint::default());
        for tick in 0..(SHAPING_RUN_CACHE_CAPACITY + 256) {
            let caption = format!("tick {tick}/1800 · score {:.2} · v={:+.2}", tick as f32 * 0.1, 0.5);
            let width = font.text_context.measure_text_width(&caption, &paint).unwrap();
            assert!(width > 0.0);
        }
    }
}
