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
    pub drawer_open: bool,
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
            viewport: 1280.0 - crate::theme::DesignTokens::light().rail_width,
            drawer_open: false,
        };
        workbench.apply_width();
        workbench
    }
}

impl Workbench {
    // Keep enough space for a conversation and its composer. The narrow
    // overlay is independent of the user's preferred wide-screen split.
    const MIN_WORKSPACE: f32 = 656.0;
    const MIN_CONTEXT: f32 = 232.0;

    pub fn compact(&self) -> bool {
        self.viewport < Self::MIN_WORKSPACE + Self::MIN_CONTEXT
    }

    pub fn context_visible(&self) -> bool {
        if self.compact() {
            self.drawer_open
        } else {
            self.context_open
        }
    }

    pub fn workspace_width(&self) -> f32 {
        if self.compact() || !self.context_open {
            return self.viewport;
        }
        self.viewport - self.split_width()
    }

    fn split_width(&self) -> f32 {
        self.context_width
            .min((self.viewport - Self::MIN_WORKSPACE).max(Self::MIN_CONTEXT))
    }

    /// Restore on actual window width so a narrow window never gives the
    /// sidebar a disproportionate amount of space.
    pub fn set_viewport(&mut self, viewport: f32) {
        self.viewport = viewport.max(640.0);
        if !self.compact() {
            self.drawer_open = false;
        }
        self.apply_width();
    }

    pub fn resized(&mut self, event: pane_grid::ResizeEvent) {
        let ratio = event.ratio.clamp(0.0, 0.48);
        self.context_width = (ratio * self.viewport).clamp(Self::MIN_CONTEXT, 400.0);
        self.apply_width();
    }

    fn apply_width(&mut self) {
        let split = self.panes.layout().splits().next().copied();
        if let Some(split) = split {
            self.panes.resize(split, self.split_width() / self.viewport);
        }
    }

    pub fn toggle_context(&mut self) {
        if self.compact() {
            self.drawer_open = !self.drawer_open;
            return;
        }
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
    fn narrow_overlay_does_not_change_the_wide_screen_preference() {
        let mut w = Workbench::default();
        w.set_viewport(656.0);
        assert!(w.compact());
        assert_eq!(w.workspace_width(), 656.0);
        assert!(!w.context_visible());
        w.toggle_context();
        assert!(w.context_visible());
        assert_eq!(w.workspace_width(), 656.0);
        w.set_viewport(888.0);
        assert!(w.context_visible());
        assert_eq!(w.workspace_width(), 656.0);
        w.toggle_context();
        w.set_viewport(720.0);
        w.toggle_context();
        w.set_viewport(1216.0);
        assert!(!w.context_visible());
        assert_eq!(w.workspace_width(), 1216.0);
    }

    #[test]
    fn width_is_clamped_and_context_can_reopen() {
        let mut workbench = Workbench::default();
        workbench.set_viewport(980.0);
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
