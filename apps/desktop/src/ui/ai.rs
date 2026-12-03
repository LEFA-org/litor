//! Online AI's dialogs: the first-use explanation, and the photo step that
//! shows exactly what is about to be sent and waits for Send.
//!
//! Drawn here, decided elsewhere (`app/ai.rs`): each function takes what it
//! shows and returns what was pressed, so a test can press every button
//! without a window, a GPU or a network.

use egui::{RichText, Ui};
use ultima_egui::icons as lucide;

use crate::i18n::{t, tf};
use crate::theme;
use crate::ui::dialogs::{self, Frame, Tint};
use crate::ui::kit;

fn muted(text: &str) -> RichText {
    RichText::new(text).size(theme::text::LABEL).color(theme::ink_muted())
}

fn body(text: &str) -> RichText {
    RichText::new(text).size(theme::text::BODY).color(theme::ink())
}

fn primary(ui: &mut Ui, label: &str) -> egui::Response {
    ui.add(ultima_egui::Button::new(label).primary().size(ultima_egui::Size::Sm))
}

fn secondary(ui: &mut Ui, label: &str) -> egui::Response {
    ui.add(ultima_egui::Button::new(label).secondary().size(ultima_egui::Size::Sm))
}

fn line(ui: &mut Ui, icon: char, text: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::MD;
        ui.label(RichText::new(icon.to_string()).font(ultima_egui::icon_font(theme::metric::ICON_SM)).color(theme::ink_muted()));
        ui.add(egui::Label::new(muted(text)).wrap());
    });
}

// ---------------------------------------------------------------------------
// first use
// ---------------------------------------------------------------------------

/// What the person chose in the explanation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExplainAction {
    /// Go to Preferences > AI.
    TurnOn,
    NotNow,
}

/// What an AI feature is, in a sentence the explanation opens with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Photo,
    Sentence,
}

/// "This needs Online AI", the first time a feature is used with it off: what
/// it is, what would be sent, to whom, and a button to the page where it is
/// turned on. Nothing has been sent.
pub fn explain(ctx: &egui::Context, what: What, switch_is_on: bool) -> Option<ExplainAction> {
    let mut action = None;
    let title = if switch_is_on { t("Allow this feature first") } else { t("This needs Online AI") };
    let under = match what {
        What::Photo => t("Finding a part from a photo sends the photo to Google Gemini."),
        What::Sentence => t("Asking the AI to rephrase sends the words you typed to Google Gemini."),
    };
    let shown = dialogs::modal(
        ctx,
        Frame { id: "litor.ai.explain", width: 440.0, icon: Some((lucide::SPARKLES, Tint::Plain)), title, under: Some(under), note: None, close: true },
        |ui| {
            dialogs::section(ui, true, None, |ui| {
                match what {
                    What::Photo => {
                        line(ui, lucide::IMAGE, t("Only the photo you choose, and only when you press Send. It is shrunk to 1024 px and its camera, place and time are removed first."))
                    }
                    What::Sentence => line(ui, lucide::SEARCH, t("Only the words of your search, and a fixed list of part, size and colour names. Nothing else.")),
                }
                line(ui, lucide::SHIELD, t("Never your models, file names or paths, or anything from LEFA."));
                line(ui, lucide::CLOUD, t("It goes to Google Gemini, with a key you provide. See Google's terms for how Google handles it."));
                line(ui, lucide::INFO, t("Searching by words, similar parts and every check keep working without it."));
            });
        },
        |ui| {
            if primary(ui, t("Turn on…")).clicked() {
                action = Some(ExplainAction::TurnOn);
            }
            if secondary(ui, t("Not now")).clicked() {
                action = Some(ExplainAction::NotNow);
            }
        },
    );
    if shown.dismissed && action.is_none() {
        action = Some(ExplainAction::NotNow);
    }
    action
}

// ---------------------------------------------------------------------------
// the photo
// ---------------------------------------------------------------------------

/// Whether a send can go, and if not, what stands in the way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendState {
    Ready { left: u32, cap: u32 },
    /// Online AI is off, or this feature is not allowed yet.
    NeedsOnline,
    /// Said in words: the day's limit is used.
    Blocked(String),
}

/// What the photo dialog shows.
pub enum PhotoView<'a> {
    Preparing { name: &'a str },
    Preview(PreviewView<'a>),
    /// A send is on its way.
    Sending,
    /// The first answer is in; the picture check is offered, with the sheet
    /// that would go.
    Offer(OfferView<'a>),
    /// The picture check is on its way.
    Checking,
    /// It did not work: why, in a sentence, and whether trying the same
    /// photo again is worth offering.
    Failed { message: &'a str, again: bool },
}

pub struct PreviewView<'a> {
    pub name: &'a str,
    pub texture: &'a egui::TextureHandle,
    /// What goes: pixels and bytes.
    pub size: (u32, u32),
    pub bytes: String,
    /// What the file was, when it was shrunk.
    pub shrunk_from: Option<(u32, u32)>,
    pub remember: &'a mut bool,
    pub state: SendState,
}

/// The picture check: what goes (the photograph again, and this sheet of
/// pictures of library parts) and what it costs.
pub struct OfferView<'a> {
    pub photo: &'a egui::TextureHandle,
    pub sheet: &'a egui::TextureHandle,
    /// Parts on the sheet.
    pub parts: usize,
    pub photo_size: (u32, u32),
    pub sheet_size: (u32, u32),
    /// Both pictures together.
    pub bytes: String,
    /// The library's names of the parts on the sheet, numbered: the other
    /// thing that goes with the pictures.
    pub names: &'a str,
    pub left: u32,
    pub cap: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhotoAction {
    /// Send the photograph and the sheet.
    SendCheck,
    /// Leave the picture check; the first answer stands.
    SkipCheck,
    Send,
    Cancel,
    /// Go to Preferences > AI.
    TurnOn,
    ChooseAnother,
    TryAgain,
}

fn plural_parts(n: usize) -> String {
    crate::i18n::plural(
        n,
        "Check it against a picture of {n} part of the library, which the description pointed to or is close to.",
        "Check it against pictures of {n} parts of the library, which the description pointed to or are close to.",
    )
}

/// The photo step.
pub fn photo(ctx: &egui::Context, view: PhotoView<'_>) -> Option<PhotoAction> {
    let mut action = None;
    let title = t("Find a part by photo");
    let frame = |under: Option<&'static str>| Frame {
        id: "litor.ai.photo",
        width: 460.0,
        icon: Some((lucide::CAMERA, Tint::Plain)),
        title,
        under,
        note: None,
        close: true,
    };
    let shown = match view {
        PhotoView::Preparing { name } => dialogs::modal(
            ctx,
            frame(Some(t("Getting the photo ready. Nothing is sent yet."))),
            |ui| {
                dialogs::section(ui, true, None, |ui| ui.label(muted(name)));
            },
            |ui| {
                if secondary(ui, t("Cancel")).clicked() {
                    action = Some(PhotoAction::Cancel);
                }
            },
        ),
        PhotoView::Sending => dialogs::modal(
            ctx,
            frame(Some(t("Waiting for Google Gemini. Searching by words still works meanwhile."))),
            |ui| {
                dialogs::section(ui, true, None, |ui| ui.add(egui::Spinner::new()));
            },
            |ui| {
                if secondary(ui, t("Stop waiting")).clicked() {
                    action = Some(PhotoAction::Cancel);
                }
            },
        ),
        PhotoView::Checking => dialogs::modal(
            ctx,
            frame(Some(t("Checking the answer against pictures of library parts. Searching by words still works meanwhile."))),
            |ui| {
                dialogs::section(ui, true, None, |ui| ui.add(egui::Spinner::new()));
            },
            |ui| {
                if secondary(ui, t("Stop waiting")).clicked() {
                    action = Some(PhotoAction::SkipCheck);
                }
            },
        ),
        PhotoView::Offer(o) => {
            let OfferView { photo, sheet, parts, photo_size, sheet_size, bytes, names, left, cap } = o;
            let counts = tf("{left} of {cap} AI requests left today", &[("left", &left), ("cap", &cap)]);
            dialogs::modal(
                ctx,
                Frame {
                    width: 520.0,
                    note: Some(&counts),
                    ..frame(Some(t("The AI has answered in words. You can check it against pictures — this is exactly what would be sent. Nothing leaves your computer until you press Send.")))
                },
                |ui| {
                    dialogs::section(ui, true, None, |ui| {
                        ui.add(egui::Label::new(body(&plural_parts(parts))).wrap());
                        let room = ui.available_width();
                        let scale = (room / sheet.size_vec2().x).min(236.0 / sheet.size_vec2().y).min(1.0);
                        ui.vertical_centered(|ui| {
                            ui.add(egui::Image::new((sheet.id(), sheet.size_vec2() * scale)).corner_radius(theme::radius::CARD));
                        });
                        ui.horizontal(|ui| {
                            let thumb = (photo.size_vec2().x * 44.0 / photo.size_vec2().y).min(72.0);
                            ui.add(egui::Image::new((photo.id(), egui::vec2(thumb, thumb * photo.size_vec2().y / photo.size_vec2().x))).corner_radius(theme::radius::CARD));
                            ui.add(egui::Label::new(muted(t("Your photo goes again, as before."))).wrap());
                        });
                    });
                    dialogs::section(ui, true, Some(theme::slot()), |ui| {
                        ui.add(
                            egui::Label::new(body(&tf(
                                "To: Google Gemini · your photo ({pw} × {ph} px) and this sheet ({sw} × {sh} px) · {bytes}",
                                &[("pw", &photo_size.0), ("ph", &photo_size.1), ("sw", &sheet_size.0), ("sh", &sheet_size.1), ("bytes", &bytes)],
                            )))
                            .wrap(),
                        );
                        line(ui, lucide::IMAGE, t("The sheet shows only pictures of parts of the library, drawn here. Nothing of yours is on it."));
                        line(ui, lucide::LIST, t("With the sheet go the library's own names of those parts, numbered like the sheet:"));
                        // Scrolls: 24 names would push the buttons out of a small window.
                        egui::ScrollArea::vertical().id_salt("litor.ai.names").max_height(54.0).show(ui, |ui| {
                            ui.add(egui::Label::new(muted(names)).wrap());
                        });
                        line(ui, lucide::SHIELD, t("The AI answers with numbers on the sheet. It cannot name a part that is not on it."));
                        line(ui, lucide::INFO, t("This is a second request and counts as one more of today's requests."));
                    });
                },
                |ui| {
                    if primary(ui, t("Send photo and sheet")).clicked() {
                        action = Some(PhotoAction::SendCheck);
                    }
                    if secondary(ui, t("Skip the check")).clicked() {
                        action = Some(PhotoAction::SkipCheck);
                    }
                },
            )
        }
        PhotoView::Failed { message, again } => dialogs::modal(
            ctx,
            frame(None),
            |ui| {
                dialogs::section(ui, true, None, |ui| {
                    line(ui, lucide::INFO, message);
                    line(ui, lucide::SEARCH, t("Searching by words still works."));
                });
            },
            |ui| {
                if again && primary(ui, t("Try again")).clicked() {
                    action = Some(PhotoAction::TryAgain);
                }
                if secondary(ui, t("Choose another photo…")).clicked() {
                    action = Some(PhotoAction::ChooseAnother);
                }
                if secondary(ui, t("Close")).clicked() {
                    action = Some(PhotoAction::Cancel);
                }
            },
        ),
        PhotoView::Preview(p) => {
            let PreviewView { name, texture, size, bytes, shrunk_from, remember, state } = p;
            let ready = matches!(state, SendState::Ready { .. });
            let counts = match &state {
                SendState::Ready { left, cap } => Some(tf("{left} of {cap} AI requests left today", &[("left", left), ("cap", cap)])),
                _ => None,
            };
            dialogs::modal(
                ctx,
                Frame { note: counts.as_deref(), ..frame(Some(t("This is exactly what will be sent. Nothing leaves your computer until you press Send."))) },
                |ui| {
                    dialogs::section(ui, true, None, |ui| {
                        let room = ui.available_width();
                        let scale = (room / texture.size_vec2().x).min(260.0 / texture.size_vec2().y).min(1.0);
                        ui.vertical_centered(|ui| {
                            ui.add(egui::Image::new((texture.id(), texture.size_vec2() * scale)).corner_radius(theme::radius::CARD));
                        });
                        ui.add(egui::Label::new(muted(name)).truncate());
                    });
                    dialogs::section(ui, true, Some(theme::slot()), |ui| {
                        ui.add(egui::Label::new(body(&tf("To: Google Gemini · {w} × {h} px · {bytes}", &[("w", &size.0), ("h", &size.1), ("bytes", &bytes)]))).wrap());
                        if let Some((w, h)) = shrunk_from {
                            ui.add(egui::Label::new(muted(&tf("Shrunk from {w} × {h} px.", &[("w", &w), ("h", &h)]))).wrap());
                        }
                        line(ui, lucide::SHIELD, t("Its camera, place and time are removed. Only the picture goes — no file name, no model."));
                        line(ui, lucide::LAYERS, t("The AI answers in words first. Then you can choose to send the same photo again, with a sheet of pictures of library parts to check it against. You see that sheet first, and each request counts."));
                        line(ui, lucide::CLOUD, t("See Google's terms for how Google handles what it receives."));
                    });
                    dialogs::section(ui, true, None, |ui| match &state {
                        SendState::Ready { .. } => {
                            kit::checkbox(ui, remember, t("Send photos, and the picture check that follows, without asking again until Litor is closed"));
                        }
                        SendState::NeedsOnline => line(ui, lucide::INFO, t("Online AI is off. Turn it on, and allow finding a part by photo, to send this.")),
                        SendState::Blocked(why) => line(ui, lucide::INFO, why),
                    });
                },
                |ui| {
                    if ready {
                        if primary(ui, t("Send")).clicked() {
                            action = Some(PhotoAction::Send);
                        }
                    } else if matches!(state, SendState::NeedsOnline) && primary(ui, t("Turn on…")).clicked() {
                        action = Some(PhotoAction::TurnOn);
                    }
                    if secondary(ui, t("Cancel")).clicked() {
                        action = Some(PhotoAction::Cancel);
                    }
                    if secondary(ui, t("Choose another photo…")).clicked() {
                        action = Some(PhotoAction::ChooseAnother);
                    }
                },
            )
        }
    };
    if shown.dismissed && action.is_none() {
        action = Some(PhotoAction::Cancel);
    }
    action
}
