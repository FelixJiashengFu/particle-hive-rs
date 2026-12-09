//! Everything the studio can be asked to do, from the dock, the command palette or the keyboard.

use hive_core::PresetInfo;

use crate::app_state::{InteractiveTool, SingleKeyShortcutMode};
use crate::cli::ColorModeChoice;
use crate::ui::panels::{DockSide, LayoutPreset, PanelId};
use crate::ui::themes::ThemePreset;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraAction {
    Iso,
    Xy,
    Xz,
    Yz,
    Fit,
}

#[derive(Clone, Copy)]
pub enum StudioAction {
    None,
    TogglePlay,
    StepOnce,
    ResetSim,
    PassesChanged,
    SelectPreset(&'static PresetInfo),
    OpenYaml,
    SaveYaml,
    SavePng,
    SaveStudioScreenshot,
    ExportXyz,
    ExportCsv,
    ExportJson,
    Camera(CameraAction),
    ToggleLanguage,
    ToggleLeft,
    ToggleRight,
    SetTool(InteractiveTool),
    ToggleAutoRotate,
    ToggleFollow,
    ToggleRecording,
    OpenPalette,
    ToggleHelp,
    ToggleTransparency,
    SetSingleKeyShortcutMode(SingleKeyShortcutMode),
    CycleSingleKeyShortcutMode,
    SetColorMode(ColorModeChoice),
    /// Open the inspector on its Appearance tab.
    OpenAppearance,
    SetTheme(&'static ThemePreset),
    /// Flip the panels between light and dark.
    ToggleTone,
    ApplyLayout(LayoutPreset),
    DockPanel(PanelId, DockSide),
}

impl StudioAction {
    pub fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    /// Keeps the first action asked for in a frame.
    pub fn or(self, other: Self) -> Self {
        if self.is_none() {
            other
        } else {
            self
        }
    }
}
