use openfo4_egui::egui::Context;
use openfo4_game::state::GameState;

use crate::render::RenderState;
use crate::ui::console::ConsoleState;
use crate::ui::debug::DebugState;
use crate::ui::hud::HudState;
use crate::ui::inventory::InventoryState;

mod animation;
pub mod console;
pub mod debug;
mod dialogue;
mod gpu;
pub mod hud;
pub mod inventory;
mod scripting;

#[derive(Clone, Debug, Default)]
pub struct UiState {
    pub debug: DebugState,
    pub inventory: InventoryState,
    pub hud: HudState,
    console: ConsoleState,
    scripting: scripting::State,
}

pub fn draw_ui(ctx: &Context, state: &mut UiState, game: &mut GameState<RenderState>) {
    debug::draw_debug_ui(ctx, &mut state.debug, &game.world);
    hud::draw_hud(ctx, &mut state.hud, &game.world, &mut game.event_bus);
    inventory::draw_inventory(ctx, &mut state.inventory, &game.world, &mut game.event_bus);
    console::draw_console(ctx, &mut state.console, game);

    if state.debug.scripting_objects_open {
        scripting::draw_objects(ctx, game, &mut state.scripting);
    }

    if state.debug.draw_gpu_memory_visualizer {
        gpu::draw_gpu_memory_visualizer(ctx, &game.renderer().renderer);
    }

    dialogue::draw(ctx, game);
}
