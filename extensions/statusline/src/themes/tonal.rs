//! Supporting badges use two surfaces from the same palette. A tint connects the
//! reasoning level to the model without giving both the full accent color.

use super::{Palette, Role, text_color};
use crate::colors::{ColorMode, mix};

impl Palette {
    pub(crate) fn fill(&self, role: Role, vivid: bool) -> [u8; 3] {
        if vivid {
            return self.rgb(role);
        }
        match role {
            Role::Model | Role::ContextWarn | Role::ContextHigh => self.rgb(role),
            Role::Thinking => mix(self.base, self.rgb(Role::Model), 30),
            Role::Path
            | Role::ContextOk
            | Role::Tokens
            | Role::Time
            | Role::State
            | Role::Session => self.raised,
            Role::Git | Role::Cache | Role::Cost | Role::Meta => self.base,
        }
    }

    pub(crate) fn text(&self, role: Role, vivid: bool, light: bool, mode: ColorMode) -> [u8; 3] {
        let color = match role {
            Role::Model | Role::ContextWarn | Role::ContextHigh => self.rgb(role),
            _ if vivid => self.rgb(role),
            _ => {
                let neutral = match (light, role) {
                    (false, Role::Path | Role::ContextOk | Role::State) => 220,
                    (false, _) => 161,
                    (true, Role::Path | Role::ContextOk | Role::State) => 43,
                    (true, _) => 87,
                };
                mix([neutral; 3], self.rgb(Role::Model), 16)
            }
        };
        text_color(color, light, mode)
    }
}
