//! Apple-Intelligence-style Writing Tools for Rust FinnOS apps.
//!
//! The panel replicates the layout and material of the macOS Writing Tools
//! popover (centered "Describe your change" capsule, two large frozen-glass
//! buttons, tone rows, separator, and chip-style formatting rows) in the
//! FinnOS turquoise intelligence accent, drawn with Cairo at device scale.

mod backend;
mod icons;
mod panel;
mod result;
mod tools;

pub use backend::{complete_action, default_port, request_action};
pub use panel::{orb_widget, WritingPanel};
pub use result::ResultView;
pub use tools::WritingTools;

/// Panel width in logical pixels (reference popover aspect ratio).
pub const PANEL_WIDTH: i32 = 276;
/// Panel height in logical pixels.
pub const PANEL_HEIGHT: i32 = 333;
/// Full widget shell including transparent shadow padding and right tail.
pub const SHELL_WIDTH: i32 = 306;
/// Full widget shell height including transparent shadow padding.
pub const SHELL_HEIGHT: i32 = 353;
/// Shadow padding around the painted panel.
pub const SHELL_PAD: i32 = 10;
/// Horizontal coordinate of the tail tip inside the shell.
pub const TAIL_TIP_X: i32 = 296;
/// Default vertical tail centre inside the shell.
pub const TAIL_CENTER_Y: i32 = 166;

/// One Writing Tools transformation shown in the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Proofread,
    Rewrite,
    Friendly,
    Professional,
    Concise,
    Summary,
    KeyPoints,
    Table,
    List,
    Translate,
    Ask(String),
    Describe(String),
}

impl Action {
    /// Visible title used in the panel and on the result review card.
    pub fn label(&self) -> &'static str {
        match self {
            Action::Proofread => "Proofread",
            Action::Rewrite => "Rewrite",
            Action::Friendly => "Friendly",
            Action::Professional => "Professional",
            Action::Concise => "Concise",
            Action::Summary => "Summary",
            Action::KeyPoints => "Key Points",
            Action::Table => "Table",
            Action::List => "List",
            Action::Translate => "Translate",
            Action::Ask(_) => "Ask FinnIntelligence",
            Action::Describe(_) => "Your change",
        }
    }

    /// System instruction sent to the local model. Always asks for only the
    /// transformed text so the result can be reviewed and applied directly.
    pub fn instruction(&self) -> String {
        match self {
            Action::Proofread => "Proofread the text the user sends: correct spelling, grammar and punctuation, keep its meaning, language and tone. Reply with only the corrected text.".to_owned(),
            Action::Rewrite => "Rewrite the text the user sends so it reads clearly and naturally. Keep its meaning, language and tone. Reply with only the rewritten text.".to_owned(),
            Action::Friendly => "Rewrite the text the user sends in a warm, friendly tone. Keep its language and meaning. Reply with only the rewritten text.".to_owned(),
            Action::Professional => "Rewrite the text the user sends in a polished, professional tone. Keep its language and meaning. Reply with only the rewritten text.".to_owned(),
            Action::Concise => "Rewrite the text the user sends to be as concise as possible without losing key points. Keep its language. Reply with only the shortened text.".to_owned(),
            Action::Summary => "Summarize the text the user sends briefly in its own language. Reply with only the summary.".to_owned(),
            Action::KeyPoints => "Extract the key points of the text the user sends as a short bulleted list, one point per line starting with \"- \". Keep its language. Reply with only the list.".to_owned(),
            Action::Table => "Convert the text the user sends into a compact Markdown table. Keep its language. Reply with only the Markdown table.".to_owned(),
            Action::List => "Convert the text the user sends into a clear list, one item per line starting with \"- \". Keep its language. Reply with only the list.".to_owned(),
            Action::Translate => "Translate the text the user sends into English. If it is already English, translate it into German. Reply with only the translation.".to_owned(),
            Action::Ask(_) => "Answer the question about the text the user sends. Reply concisely in the user's language.".to_owned(),
            Action::Describe(change) => format!(
                "Apply this change request to the text the user sends: {}. Keep its language and meaning unless the request asks otherwise. Reply with only the changed text.",
                change.trim()
            ),
        }
    }

    /// User message sent alongside [`Self::system_prompt`]. Questions carry
    /// the question first; every other action sends the text itself.
    pub fn user_prompt(&self, text: &str) -> String {
        match self {
            Action::Ask(question) => format!("Question: {}\n\nText:\n{}", question.trim(), text),
            _ => text.to_owned(),
        }
    }

    /// Full system prompt for the loopback chat endpoint. The explicit
    /// language rule stops models from answering in English just because the
    /// instruction is written in English.
    pub fn system_prompt(&self) -> String {
        format!(
            "You are FinnIntelligence, the FinnOS writing assistant. {} Always write the reply in the language of the text the user sends, even when this instruction is English. Only change language when the task is a translation or the user explicitly asks for another language.",
            self.instruction()
        )
    }
}

/// GTK stylesheet for the panel, review card, and popover chrome. Appended to
/// the live FinnUI theme so light/dark switches apply without restarting apps.
pub fn theme_css(dark: bool) -> String {
    if dark {
        r#"
.writing-entry { background: transparent; border: none; box-shadow: none; padding: 0; margin: 0; min-height: 0; color: #F5F7FA; font-family: "Fixel Display", sans-serif; font-size: 13px; }
.writing-label { color: #F5F7FA; font-family: "Fixel Display", sans-serif; font-size: 13px; font-weight: 400; }
.writing-big-label { color: #F5F7FA; font-family: "Fixel Display", sans-serif; font-size: 13px; font-weight: 500; }
.writing-placeholder { color: #949DAE; font-family: "Fixel Display", sans-serif; font-size: 13px; font-weight: 400; }
.writing-extra-label { color: #F5F7FA; font-family: "Fixel Display", sans-serif; font-size: 12px; font-weight: 500; }
.writing-result { background-color: rgba(23,27,36,0.94); border: 0.75px solid rgba(255,255,255,0.13); border-radius: 12px; padding: 12px; box-shadow: 0 12px 28px rgba(0,0,0,0.38); min-width: 252px; }
.writing-title { color: #F5F7FA; font-family: "Fixel Display", sans-serif; font-size: 13px; font-weight: 500; }
.writing-status { color: #949DAE; font-family: "Fixel Display", sans-serif; font-size: 12px; font-weight: 400; }
.writing-preview, .writing-preview text { background: transparent; color: #F5F7FA; font-family: "Fixel Display", sans-serif; font-size: 13px; }
.writing-preview { padding: 2px 0; }
.writing-btn { background: rgba(255,255,255,0.07); color: #F5F7FA; border: none; border-radius: 8px; min-height: 28px; padding: 0 12px; font-family: "Fixel Display", sans-serif; font-size: 12px; font-weight: 500; box-shadow: none; text-shadow: none; }
.writing-btn:hover { background: rgba(255,255,255,0.12); }
.writing-btn:active { background: rgba(255,255,255,0.18); }
.writing-btn.primary { background: #0066DB; color: #FFFFFF; }
.writing-btn.primary:hover { background: #1A7AF0; }
.writing-btn.primary:active { background: #0057BD; }
"#
        .to_owned()
    } else {
        r#"
.writing-entry { background: transparent; border: none; box-shadow: none; padding: 0; margin: 0; min-height: 0; color: #0F141A; font-family: "Fixel Display", sans-serif; font-size: 13px; }
.writing-label { color: #0F141A; font-family: "Fixel Display", sans-serif; font-size: 13px; font-weight: 400; }
.writing-big-label { color: #0F141A; font-family: "Fixel Display", sans-serif; font-size: 13px; font-weight: 500; }
.writing-placeholder { color: #646D7A; font-family: "Fixel Display", sans-serif; font-size: 13px; font-weight: 400; }
.writing-extra-label { color: #0F141A; font-family: "Fixel Display", sans-serif; font-size: 12px; font-weight: 500; }
.writing-result { background-color: rgba(251,251,253,0.95); border: 0.75px solid rgba(0,0,0,0.08); border-radius: 12px; padding: 12px; box-shadow: 0 8px 24px rgba(0,0,0,0.16); min-width: 252px; }
.writing-title { color: #0F141A; font-family: "Fixel Display", sans-serif; font-size: 13px; font-weight: 500; }
.writing-status { color: #646D7A; font-family: "Fixel Display", sans-serif; font-size: 12px; font-weight: 400; }
.writing-preview, .writing-preview text { background: transparent; color: #0F141A; font-family: "Fixel Display", sans-serif; font-size: 13px; }
.writing-preview { padding: 2px 0; }
.writing-btn { background: rgba(15,20,26,0.05); color: #0F141A; border: none; border-radius: 8px; min-height: 28px; padding: 0 12px; font-family: "Fixel Display", sans-serif; font-size: 12px; font-weight: 500; box-shadow: none; text-shadow: none; }
.writing-btn:hover { background: rgba(15,20,26,0.09); }
.writing-btn:active { background: rgba(15,20,26,0.14); }
.writing-btn.primary { background: #0066DB; color: #FFFFFF; }
.writing-btn.primary:hover { background: #1A7AF0; }
.writing-btn.primary:active { background: #0057BD; }
"#
        .to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_have_apple_labels_and_single_text_instructions() {
        let labels: Vec<&str> = [
            Action::Proofread,
            Action::Rewrite,
            Action::Friendly,
            Action::Professional,
            Action::Concise,
            Action::Summary,
            Action::KeyPoints,
            Action::Table,
            Action::List,
            Action::Translate,
            Action::Ask("why?".into()),
        ]
        .iter()
        .map(Action::label)
        .collect();
        assert_eq!(
            labels,
            vec![
                "Proofread",
                "Rewrite",
                "Friendly",
                "Professional",
                "Concise",
                "Summary",
                "Key Points",
                "Table",
                "List",
                "Translate",
                "Ask FinnIntelligence"
            ]
        );
        let ask = Action::Ask("When does it ship?".into());
        assert!(ask.user_prompt("Ship tomorrow.").starts_with("Question: When does it ship?"));
        assert_eq!(Action::Proofread.user_prompt("Text"), "Text");
        for action in [Action::Proofread, Action::Rewrite, Action::Summary] {
            let prompt = action.system_prompt();
            assert!(prompt.contains("Reply with only"));
            assert!(prompt.starts_with("You are FinnIntelligence"));
        }
        assert!(Action::Describe("make it warmer".into())
            .instruction()
            .contains("make it warmer"));
    }

    #[test]
    fn theme_css_matches_appearance() {
        let light = theme_css(false);
        let dark = theme_css(true);
        assert!(light.contains(".writing-result"));
        assert!(dark.contains(".writing-btn.primary"));
        assert!(light.contains("#0066DB"));
        assert!(dark.contains("#0066DB"));
        assert!(light.contains("#0F141A"));
        assert!(dark.contains("#F5F7FA"));
        assert_ne!(light, dark);
    }
}
