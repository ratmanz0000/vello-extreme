mod common;

use vello_extreme::wgpu::Backend;

#[test]
#[ignore = "Requires Vulkan"]
fn tile_edges_returns_and_edits() {
    common::tile_edges_returns_and_edits(Backend::Vulkan);
}

#[test]
#[ignore = "Requires Vulkan"]
fn damage_and_prediction_match_a_full_redraw() {
    common::damage_and_prediction_match_a_full_redraw(Backend::Vulkan);
}

#[cfg(feature = "wgpu30")]
#[test]
#[ignore = "Requires Vulkan"]
fn viewport_returns() {
    common::viewport_returns(Backend::Vulkan);
}
