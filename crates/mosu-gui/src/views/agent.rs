//! IM Butler Agent view:
//! - Natural-language Q&A input
//! - Unrestricted Read-Only SQL Sandbox panel (live table output + Authorizer denial alert)
//! - `iced::widget::canvas` multi-agent branch tree swimlanes & cubic Bezier curves
//! - Pooled number anti-hallucination audit & 5-stage contract badges
//! - `~/.mosu/runs/` history list

use iced::mouse;
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Path, Stroke, Text};
use iced::widget::{Column, Row, button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Color, Element, Length, Pixels, Point, Rectangle, Renderer, Theme};
use mosu_agent::{BranchNode, BranchTree};

use crate::demo;
use crate::state::{Message, MosuApp, format_timestamp_ms};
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
#[must_use]
pub fn view(app: &MosuApp, t: DesignTokens) -> Element<'_, Message> {
    // 1. Natural language Q&A box
    let ask_btn = if app.agent_loading {
        button(text("AI 取证分析中...").size(t.font_sm))
            .padding([10, 18])
            .style(theme::button_secondary(t))
    } else {
        button(text("发起只读分析").size(t.font_sm))
            .padding([10, 18])
            .style(theme::button_primary(t))
            .on_press(Message::AskAgent)
    };

    let mut ask_col = column![
        row![
            text("IM 管家自然语言提问（全库只读取证）")
                .size(t.font_md)
                .color(t.text_primary)
                .width(Length::Fill),
            text(format!(
                "取证: {} · 成文: {}",
                app.collect_model_input,
                if app.write_model_input.trim().is_empty() {
                    "单模型"
                } else {
                    app.write_model_input.as_str()
                }
            ))
            .size(t.font_xs)
            .color(t.text_muted),
        ]
        .align_y(Alignment::Center),
        row![
            text_input("向 IM 管家提问（例如：统计本月聊天与深夜活跃度）...", &app.agent_question)
                .on_input(Message::AgentQuestionChanged)
                .on_submit(Message::AskAgent)
                .padding(10)
                .size(t.font_sm)
                .style(theme::text_input_style(t))
                .width(Length::Fill),
            ask_btn,
        ]
        .spacing(t.space_sm),
    ]
    .spacing(t.space_sm);

    if let Some(err) = &app.agent_error {
        ask_col = ask_col.push(
            container(text(err).size(t.font_xs).color(t.status_warn))
                .width(Length::Fill)
                .padding(t.space_sm)
                .style(theme::container_badge(
                    Color { a: 0.14, ..t.status_warn },
                    t.status_warn,
                    t.radius_sm,
                )),
        );
    }

    ask_col = ask_col.push(
        container(
            text(demo::mask_content(&app.agent_answer, app.demo_mode))
                .size(t.font_sm)
                .color(t.text_secondary),
        )
        .width(Length::Fill)
        .padding(t.space_sm)
        .style(theme::container_elevated(t)),
    );

    let ask_card = container(ask_col)
        .width(Length::Fill)
        .padding(t.space_md)
        .style(theme::container_card(t));

    // 2. Unrestricted Read-Only SQL Sandbox panel
    let sql_presets = row![
        button(text("按平台统计").size(t.font_xs))
            .padding([4, 10])
            .style(theme::button_secondary(t))
            .on_press(Message::SelectSqlPreset(
                "SELECT source, COUNT(*) AS msg_count FROM unified_messages GROUP BY source ORDER BY msg_count DESC".to_string()
            )),
        button(text("会话 Top 10").size(t.font_xs))
            .padding([4, 10])
            .style(theme::button_secondary(t))
            .on_press(Message::SelectSqlPreset(
                "SELECT source, title, message_count FROM unified_sessions ORDER BY message_count DESC LIMIT 10".to_string()
            )),
        button(text("测试写入拦截 (DELETE)").size(t.font_xs))
            .padding([4, 10])
            .style(theme::button_secondary(t))
            .on_press(Message::SelectSqlPreset(
                "DELETE FROM unified_messages".to_string()
            )),
    ]
    .spacing(t.space_xs);

    let sql_output: Element<'_, Message> = if let Some(err) = &app.sql_error {
        container(text(err).size(t.font_sm).color(t.status_err))
            .width(Length::Fill)
            .padding(t.space_sm)
            .style(theme::container_badge(
                Color { a: 0.14, ..t.status_err },
                t.status_err,
                t.radius_sm,
            ))
            .into()
    } else if let Some(res) = &app.sql_result {
        let mut table = Column::new().spacing(4);
        let mut header = Row::new().spacing(t.space_md);
        for col_name in &res.columns {
            header = header.push(
                text(col_name.as_str())
                    .size(t.font_xs)
                    .color(t.accent_primary)
                    .width(Length::Fill),
            );
        }
        table = table.push(header);

        for row_vals in res.rows.iter().take(12) {
            let mut r = Row::new().spacing(t.space_md);
            for cell in row_vals {
                let rendered = match cell {
                    serde_json::Value::String(s) => demo::mask_content(s, app.demo_mode),
                    other => other.to_string(),
                };
                r = r.push(
                    text(rendered)
                        .size(t.font_xs)
                        .color(t.text_primary)
                        .width(Length::Fill),
                );
            }
            table = table.push(r);
        }

        container(
            column![
                text(format!(
                    "返回 {} 行 · 耗时 {} ms{}",
                    res.row_count,
                    res.elapsed_ms,
                    if res.truncated { " (已截断)" } else { "" }
                ))
                .size(t.font_xs)
                .color(t.status_ok),
                table,
            ]
            .spacing(t.space_xs),
        )
        .width(Length::Fill)
        .padding(t.space_sm)
        .style(theme::container_elevated(t))
        .into()
    } else {
        text("全放开只读 SQL 沙箱：任意 SELECT / JOIN / CTE 直接执行，所有写入/DDL/PRAGMA 均由 SQLite Authorizer 硬件级拒绝。")
            .size(t.font_xs)
            .color(t.text_muted)
            .into()
    };

    let sql_card = container(
        column![
            row![
                text("全放开只读 SQL 沙箱").size(t.font_md).color(t.text_primary).width(Length::Fill),
                sql_presets,
            ]
            .align_y(Alignment::Center),
            row![
                text_input("输入只读 SQL...", &app.sql_input)
                    .on_input(Message::SqlInputChanged)
                    .on_submit(Message::ExecuteSql)
                    .padding(10)
                    .size(t.font_sm)
                    .style(theme::text_input_style(t))
                    .width(Length::Fill),
                button(text("执行 SQL").size(t.font_sm))
                    .padding([10, 18])
                    .style(theme::button_primary(t))
                    .on_press(Message::ExecuteSql),
            ]
            .spacing(t.space_sm),
            sql_output,
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    // 3. Multi-agent branch tree swimlane Canvas
    let settlement = app.branch_tree.settlement_report();
    let tree_canvas: Canvas<BranchTreeCanvas, Message> = Canvas::new(BranchTreeCanvas {
        tree: app.branch_tree.clone(),
        demo_mode: app.demo_mode,
        tokens: t,
    })
    .width(Length::Fill)
    .height(Length::Fixed(220.0));

    let tree_card = container(
        column![
            row![
                text("多代理分支树泳道可视化 (8 色泳道 + 贝塞尔连线)")
                    .size(t.font_md)
                    .color(t.text_primary)
                    .width(Length::Fill),
                text(format!(
                    "已结算 {} · 已采信 {} · 未结算 {}",
                    settlement.settled_ids.len(),
                    settlement.adopted_ids.len(),
                    settlement.unsettled_ids.len()
                ))
                .size(t.font_xs)
                .color(if settlement.settled {
                    t.status_ok
                } else {
                    t.status_warn
                }),
                button(text("重置示例树").size(t.font_xs))
                    .padding([4, 10])
                    .style(theme::button_secondary(t))
                    .on_press(Message::SimulateBranchTree),
            ]
            .spacing(t.space_sm)
            .align_y(Alignment::Center),
            text("图例：实心绿环 = 已采信 (Adopted) · 实心泳道色 = 已回传 (Delivered) · 琥珀虚环 = 未结算 (Unsettled)")
                .size(t.font_xs)
                .color(t.text_muted),
            tree_canvas,
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    // 4. Number audit & 5-stage contract badges
    let audit_row = row![
        audit_badge("主证据池验证", app.number_audit.primary_verified.len(), t.status_ok, t),
        audit_badge("子代理转述 (Relayed)", app.number_audit.relayed.len(), t.status_warn, t),
        audit_badge("无出处数字 (Unverified)", app.number_audit.unverified.len(), t.status_err, t),
    ]
    .spacing(t.space_sm);

    let mut stage_row = Row::new().spacing(t.space_xs);
    if let Some(contract) = &app.contract_report {
        for stage in &contract.stages {
            let color = if stage.ok_to_proceed {
                t.status_ok
            } else {
                t.status_err
            };
            stage_row = stage_row.push(
                container(
                    column![
                        text(&stage.label).size(t.font_xs).color(color),
                        text(format!("{:?}", stage.status)).size(t.font_xs).color(t.text_muted),
                    ]
                    .spacing(2),
                )
                .width(Length::Fill)
                .padding([6, 8])
                .style(theme::container_elevated(t)),
            );
        }
    }

    let audit_card = container(
        column![
            text("数字反幻觉审计 & 五环节契约状态")
                .size(t.font_md)
                .color(t.text_primary),
            audit_row,
            stage_row,
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    // 5. ~/.mosu/runs/ history list
    let mut runs_col = Column::new().spacing(t.space_xs);
    if app.run_summaries.is_empty() {
        runs_col = runs_col.push(
            text(format!(
                "目录 {} 暂无持久化运行记录。",
                demo::mask_path(&app.runs_dir.display().to_string(), app.demo_mode)
            ))
            .size(t.font_xs)
            .color(t.text_muted),
        );
    } else {
        for run in &app.run_summaries {
            let selected = app.selected_run_id.as_deref() == Some(run.id.as_str());
            runs_col = runs_col.push(
                button(
                    row![
                        text(demo::mask_content(&run.question, app.demo_mode))
                            .size(t.font_sm)
                            .color(t.text_primary)
                            .width(Length::Fill),
                        text(format!("{} 证据 · {}", run.evidence_count, format_timestamp_ms(run.created_at_ms)))
                            .size(t.font_xs)
                            .color(t.text_muted),
                    ]
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding([8, 12])
                .style(theme::button_nav(t, selected))
                .on_press(Message::LoadRunRecord(run.id.clone())),
            );
        }
    }

    let runs_card = container(
        column![
            text("历史运行记录 (~/.mosu/runs/)").size(t.font_md).color(t.text_primary),
            runs_col,
        ]
        .spacing(t.space_sm),
    )
    .width(Length::Fill)
    .padding(t.space_md)
    .style(theme::container_card(t));

    let body = column![ask_card, sql_card, tree_card, audit_card, runs_card]
        .spacing(t.space_md)
        .width(Length::Fill);

    scrollable(body).height(Length::Fill).into()
}

fn audit_badge<'a>(
    label: &'a str,
    count: usize,
    color: Color,
    t: DesignTokens,
) -> Element<'a, Message> {
    container(
        row![
            text(label).size(t.font_xs).color(color),
            text(count.to_string()).size(t.font_md).color(t.text_primary),
        ]
        .spacing(t.space_sm)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([8, 12])
    .style(theme::container_elevated(t))
    .into()
}

/// Custom `iced::widget::canvas` program rendering the multi-agent branch tree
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
                frame.stroke(&guide, Stroke::default().with_color(lane_col).with_width(1.0));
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
            let goal_short = demo::mask_content(&node.goal, self.demo_mode);
            frame.fill_text(Text {
                content: format!("[{status_tag}] {goal_short}"),
                position: Point::new(center.x + 14.0, center.y - 7.0),
                color: self.tokens.text_primary,
                size: Pixels(11.0),
                ..Text::default()
            });
        }

        vec![frame.into_geometry()]
    }
}
