use makepad_widgets::*;
pub mod film_strip;
pub mod image_card;
pub mod image_grid;
pub mod zoomable_view;
pub fn script_mod(vm: &mut ScriptVm) {
    image_card::script_mod(vm);
    image_grid::script_mod(vm);
    film_strip::script_mod(vm);
    zoomable_view::script_mod(vm);
}