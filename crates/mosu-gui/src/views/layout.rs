//! Resizable workbench geometry owned by the app rather than by paint state.
use iced::widget::pane_grid::{self, Axis, Pane, State};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkPane {
    Context,
    Workspace,
}

#[derive(Debug, Clone)]
pub struct Workbench {
    pub panes: State<WorkPane>,
    pub context_open: bool,
    pub context_width: f32,
    pub viewport: f32,
}

impl Default for Workbench {
    fn default() -> Self {
        let (mut panes, context) = State::new(WorkPane::Context);
        panes
            .split(Axis::Vertical, context, WorkPane::Workspace)
            .expect("single pane can split");
        let mut workbench = Self {
            panes,
            context_open: true,
            context_width: 300.0,
            viewport: 1224.0,
        };
        workbench.apply_width();
        workbench
    }
}

impl Workbench {
    /// Restore on actual window width so a narrow window never gives the
    /// sidebar a disproportionate amount of space.
    pub fn set_viewport(&mut self, viewport: f32) {
        self.viewport = viewport.max(640.0);
        self.apply_width();
    }

    pub fn resized(&mut self, event: pane_grid::ResizeEvent) {
        let ratio = event.ratio.clamp(0.16, 0.48);
        self.context_width = (ratio * self.viewport).clamp(208.0, 400.0);
        self.apply_width();
    }

    fn context_ratio(&self) -> f32 {
        let max = if self.viewport < 800.0 { 0.30 } else { 0.45 };
        (self.context_width / self.viewport).clamp(0.16, max)
    }

    fn apply_width(&mut self) {
        let split = self.panes.layout().splits().next().copied();
        if let Some(split) = split {
            self.panes.resize(split, self.context_ratio());
        }
    }

    pub fn toggle_context(&mut self) {
        if self.context_open {
            if let Some(context) = self.pane_of(WorkPane::Context) {
                self.panes.close(context);
                self.context_open = false;
            }
        } else {
            let Some(workspace) = self.pane_of(WorkPane::Workspace) else {
                return;
            };
            if let Some((inserted, _)) =
                self.panes
                    .split(Axis::Vertical, workspace, WorkPane::Context)
            {
                // `split` appends on the right; swap the states so context stays
                // on the left and the work surface retains the larger region.
                self.panes.swap(workspace, inserted);
                self.context_open = true;
                self.apply_width();
            }
        }
    }

    fn pane_of(&self, target: WorkPane) -> Option<Pane> {
        self.panes
            .iter()
            .find_map(|(pane, state)| (*state == target).then_some(*pane))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compact_window_keeps_most_of_the_width_for_content() {
        let mut workbench = Workbench::default();
        let saved_width = workbench.context_width;
        workbench.set_viewport(660.0);
        assert!(workbench.context_ratio() <= 0.30);
        assert_eq!(workbench.context_width, saved_width);
        workbench.set_viewport(900.0);
        assert_eq!(workbench.context_ratio(), saved_width / 900.0);
    }

    #[test]
    fn width_is_clamped_and_context_can_reopen() {
        let mut workbench = Workbench::default();
        workbench.set_viewport(880.0);
        assert!(workbench.context_width <= 400.0);
        assert_eq!(workbench.panes.len(), 2);
        workbench.toggle_context();
        assert_eq!(workbench.panes.len(), 1);
        assert!(
            workbench
                .panes
                .iter()
                .all(|(_, p)| *p == WorkPane::Workspace)
        );
        workbench.toggle_context();
        assert_eq!(workbench.panes.len(), 2);
        assert!(workbench.panes.iter().any(|(_, p)| *p == WorkPane::Context));
        assert!(
            workbench
                .panes
                .iter()
                .any(|(_, p)| *p == WorkPane::Workspace)
        );
        let sizes = iced::Size::new(824.0, 700.0);
        let regions = workbench.panes.layout().pane_regions(0.0, 50.0, sizes);
        let context = workbench.pane_of(WorkPane::Context).unwrap();
        let workspace = workbench.pane_of(WorkPane::Workspace).unwrap();
        assert!(regions[&context].x < regions[&workspace].x);
        assert!(regions[&context].width < regions[&workspace].width);
    }
}
