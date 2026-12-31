// SPDX-License-Identifier: MIT
#![cfg(not(target_arch = "wasm32"))]

#[test]
fn visiting_preferences_never_opens_a_browser_on_its_own() {
    let context = egui::Context::default();
    let mut output = context.run_ui(egui::RawInput::default(), |ui| {
        assert!(!nodalia_cloud_ui::preferences(ui, "circuito", "es"));
    });
    output.textures_delta.clear();
    for command in &output.platform_output.commands {
        assert!(!matches!(command, egui::OutputCommand::OpenUrl(_)));
    }
}
