//! IM Butler Agent view:
//! - Natural-language Q&A input
//! - Unrestricted Read-Only SQL Sandbox panel (live table output + Authorizer denial alert)
//! - `iced::widget::canvas` multi-agent branch tree swimlanes & cubic Bezier curves
//! - Pooled number anti-hallucination audit & 5-stage contract badges
//! - `~/.mosu/runs/` history list

use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke, Text};
use iced::widget::{Space, button, column, container, row, text};
use iced::{Alignment, Color, Element, Length, Pixels, Point, Rectangle, Renderer, Theme};
use mosu_agent::{BranchNode, BranchTree};

use super::components::sensitive_text;
use crate::state::Message;
use crate::theme::{self, DesignTokens};

/// Flattened layout node computed from a [`BranchTree`] for Canvas rendering
/// and headless unit-test verification.
#[derive(Debug, Clone, PartialEq)]
pub struct BranchRenderNode {
    pub id: String,
    pub goal: String,
    pub lane: usize,
    pub depth: usize,
    pub parent_index: Option<usize>,
    pub delivered: bool,
    pub adopted: bool,
    pub settled: bool,
    pub x: f32,
    pub y: f32,
}

/// Computes deterministic swimlane coordinates for every node in `tree`.
#[must_use]
pub fn layout_branch_tree(tree: &BranchTree, width: f32, height: f32) -> Vec<BranchRenderNode> {
    let settlement = tree.settlement_report();
    let mut nodes = Vec::new();

    fn walk(
        node: &BranchNode,
        parent_idx: Option<usize>,
        settled_ids: &[String],
        out: &mut Vec<BranchRenderNode>,
    ) {
        let idx = out.len();
        out.push(BranchRenderNode {
            id: node.id.clone(),
            goal: node.goal.clone(),
            lane: node.lane,
            depth: node.depth,
            parent_index: parent_idx,
            delivered: node.delivered,
            adopted: node.adopted,
            settled: settled_ids.iter().any(|id| id == &node.id),
            x: 0.0,
            y: 0.0,
        });
        for child in &node.children {
            walk(child, Some(idx), settled_ids, out);
        }
    }

    for root in &tree.roots {
        walk(root, None, &settlement.settled_ids, &mut nodes);
    }

    if nodes.is_empty() {
        return nodes;
    }

    let max_depth = nodes.iter().map(|n| n.depth).max().unwrap_or(0).max(1);
    let max_lane = nodes.iter().map(|n| n.lane).max().unwrap_or(0);
    let lane_count = (max_lane + 1).max(1);

    let pad_x = 90.0_f32;
    let pad_y = 38.0_f32;
    let usable_w = (width - pad_x * 2.0).max(120.0);
    let usable_h = (height - pad_y * 2.0).max(80.0);

    let step_x = usable_w / (max_depth as f32 + 1.0);
    let step_y = if lane_count > 1 {
        usable_h / (lane_count as f32 - 1.0)
    } else {
        0.0
    };

    // Track per-(lane, depth) sibling offsets so children on the same lane do not overlap.
    let mut slot_counts = std::collections::HashMap::<(usize, usize), usize>::new();
    for item in &mut nodes {
        let count = slot_counts.entry((item.lane, item.depth)).or_insert(0);
        let sibling_offset = (*count as f32) * 26.0;
        *count += 1;

        item.x = pad_x + (item.depth as f32 + 1.0) * step_x;
        item.y = pad_y + (item.lane as f32) * step_y + sibling_offset;
    }

    nodes
}

/// Renders the IM Butler Agent workbench view.
pub use super::agent_conversation::{context_view, view};

pub(super) fn approval_card(
    request: &crate::backend::AgentActionRequest,
    demo_mode: bool,
    t: DesignTokens,
) -> Element<'_, Message> {
    let media = request
        .media_path
        .as_deref()
        .map(|path| {
            format!(
                "{} · {}",
                request.media_kind.label(),
                sensitive_text(path, demo_mode)
            )
        })
        .unwrap_or_else(|| request.media_kind.label().to_string());
    container(
        column![
            row![
                theme::icon("shield", t.status_warn),
                text("待审批外部动作").size(t.font_sm).color(t.status_warn),
                Space::new().width(Length::Fill),
                text(request.channel.label())
                    .size(t.font_xs)
                    .color(t.text_secondary),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
            text(format!(
                "目标  {}",
                sensitive_text(&request.target, demo_mode)
            ))
            .size(t.font_xs)
            .color(t.text_secondary),
            text(format!(
                "正文  {}",
                sensitive_text(&request.text, demo_mode)
            ))
            .size(t.font_xs)
            .color(t.text_primary),
            text(format!("附件  {media}"))
                .size(t.font_xs)
                .color(t.text_muted),
            row![
                button(text("确认执行").size(t.font_xs))
                    .padding([6, 11])
                    .style(theme::button_primary(t))
                    .on_press_maybe((!demo_mode).then_some(Message::ConfirmAgentAction)),
                button(text("取消").size(t.font_xs))
                    .padding([6, 11])
                    .style(theme::button_secondary(t))
                    .on_press(Message::CancelAgentAction),
            ]
            .spacing(6),
        ]
        .spacing(5),
    )
    .width(Length::Fill)
    .padding([9, 16])
    .style(theme::container_overlay(t))
    .into()
}

/// with 8-color swimlanes, cubic Bezier curves, and delivered/adopted/unsettled states.
pub struct BranchTreeCanvas {
    pub tree: BranchTree,
    pub demo_mode: bool,
    pub tokens: DesignTokens,
}

impl canvas::Program<Message> for BranchTreeCanvas {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let laid_out = layout_branch_tree(&self.tree, bounds.width, bounds.height);

        let root_origin = Point::new(42.0, bounds.height * 0.5);

        // Draw subtle horizontal swimlane guide lines
        let max_lane = laid_out.iter().map(|n| n.lane).max().unwrap_or(0);
        for lane in 0..=max_lane {
            if let Some(first_on_lane) = laid_out.iter().find(|n| n.lane == lane) {
                let lane_col = Color {
                    a: 0.14,
                    ..self.tokens.lane_color(lane)
                };
                let guide = Path::line(
                    Point::new(root_origin.x, first_on_lane.y),
                    Point::new(bounds.width - 16.0, first_on_lane.y),
                );
                frame.stroke(
                    &guide,
                    Stroke::default().with_color(lane_col).with_width(1.0),
                );
            }
        }

        // Draw cubic Bezier edges from Main (root_origin) or parent node -> child node
        for node in &laid_out {
            let from = node
                .parent_index
                .and_then(|pi| laid_out.get(pi))
                .map_or(root_origin, |p| Point::new(p.x, p.y));
            let to = Point::new(node.x, node.y);
            let mid_x = (from.x + to.x) * 0.5;
            let curve = Path::new(|b| {
                b.move_to(from);
                b.bezier_curve_to(Point::new(mid_x, from.y), Point::new(mid_x, to.y), to);
            });
            let stroke_color = if node.settled {
                self.tokens.lane_color(node.lane)
            } else {
                self.tokens.status_warn
            };
            frame.stroke(
                &curve,
                Stroke::default().with_color(stroke_color).with_width(2.2),
            );
        }

        // Draw Main coordinator root node
        frame.fill(&Path::circle(root_origin, 12.0), self.tokens.accent_primary);
        frame.fill_text(Text {
            content: "主代理".to_string(),
            position: Point::new(root_origin.x - 18.0, root_origin.y + 16.0),
            color: self.tokens.text_primary,
            size: Pixels(11.0),
            font: crate::theme::default_cjk_font(),
            ..Text::default()
        });

        // Draw branch nodes with distinct visual encodings for Adopted / Delivered / Unsettled
        for node in &laid_out {
            let center = Point::new(node.x, node.y);
            let lane_col = self.tokens.lane_color(node.lane);

            if node.adopted {
                // Outer green adoption halo
                frame.stroke(
                    &Path::circle(center, 12.0),
                    Stroke::default()
                        .with_color(self.tokens.status_ok)
                        .with_width(2.5),
                );
                frame.fill(&Path::circle(center, 8.0), lane_col);
            } else if node.delivered && node.settled {
                frame.fill(&Path::circle(center, 8.5), lane_col);
            } else {
                // Unsettled / in-flight ring
                frame.fill(&Path::circle(center, 8.5), self.tokens.bg_card);
                frame.stroke(
                    &Path::circle(center, 8.5),
                    Stroke::default()
                        .with_color(self.tokens.status_warn)
                        .with_width(2.5),
                );
            }

            let status_tag = if node.adopted {
                "已采信"
            } else if node.delivered {
                "已回传"
            } else {
                "未结算"
            };
            let goal_short = sensitive_text(&node.goal, self.demo_mode);
            frame.fill_text(Text {
                content: format!("[{status_tag}] {goal_short}"),
                position: Point::new(center.x + 14.0, center.y - 7.0),
                color: self.tokens.text_primary,
                size: Pixels(11.0),
                font: crate::theme::default_cjk_font(),
                ..Text::default()
            });
        }

        vec![frame.into_geometry()]
    }
}
