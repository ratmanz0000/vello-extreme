mod common;

use vello_extreme::wgpu::Backend;

#[test]
#[ignore = "Requires OpenGL"]
fn tile_edges_returns_and_edits() {
    common::tile_edges_returns_and_edits(Backend::Gl);
}

#[test]
#[ignore = "Requires OpenGL"]
fn damage_and_prediction_match_a_full_redraw() {
    common::damage_and_prediction_match_a_full_redraw(Backend::Gl);
}

#[cfg(feature = "wgpu30")]
#[test]
#[ignore = "Requires Gl"]
fn viewport_returns() {
    common::viewport_returns(Backend::Gl);
}
