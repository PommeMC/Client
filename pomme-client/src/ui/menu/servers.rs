use super::*;

impl MainMenu {
    /// Vanilla `ServerList.get`, as quick play and Direct Connection join:
    /// the saved server at `address`, or a fresh one.
    // TODO: vanilla then saves a server it didn't find, hidden for a direct
    // connection.
    pub fn saved_server(&self, address: &str) -> JoinedServer {
        joined_server(self.saved_entry(address), address)
    }

    fn saved_entry(&self, address: &str) -> Option<&ServerEntry> {
        self.server_list
            .servers
            .iter()
            .find(|entry| entry.address == address)
    }

    /// Vanilla `ServerList.saveSingleServer`.
    pub fn save_pack_status(&mut self, server: &JoinedServer) {
        self.server_list.save_pack_status(server);
    }

    pub(super) fn build_server_list(
        &mut self,
        screen_w: f32,
        screen_h: f32,
        input: &MenuInput,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let gs = self.gui_scale(screen_w, screen_h);
        let header_h = HEADER_FOOTER_H * gs;
        let sep_h = SEP_H * gs;
        let entry_h = ENTRY_H * gs;
        let row_w = ROW_W * gs;
        let gap = BTN_GAP * gs;
        let fs = common::FONT_SIZE * gs;
        let btn_h = common::BTN_H * gs;
        let top_w = TOP_BTN_W * gs;
        let bot_w = BOT_BTN_W * gs;
        let cursor = input.cursor;
        let clicked = input.clicked;

        let footer_h = 60.0 * gs;
        let list_top = header_h;
        let list_bottom = screen_h - footer_h;
        let list_h = list_bottom - list_top;

        let mut elements = vec![MenuElement::BlurBackground];
        let mut action = MenuAction::None;
        let mut any_hovered = false;

        if input.f5 {
            self.refresh_servers();
        }
        if input.escape {
            self.set_screen(Screen::Main, key_bindings);
            return MainMenuResult {
                elements: vec![MenuElement::BlurBackground],
                action: MenuAction::None,
                cursor_pointer: false,
                clicked_button: false,
            };
        }

        elements.push(MenuElement::Text {
            x: common::gui_half_width(screen_w, gs),
            y: (header_h - fs) / 2.0,
            text: "Play Multiplayer".into(),
            scale: fs,
            color: WHITE,
            centered: true,
        });

        push_menu_backdrop(&mut elements, 0.0, list_top, screen_w, list_h, gs);

        push_separator(&mut elements, 0.0, list_top - sep_h, screen_w, sep_h);
        push_separator(&mut elements, 0.0, list_bottom, screen_w, sep_h);

        let list_pad = 4.0 * gs;
        let entries_h = self.server_list.servers.len() as f32 * entry_h;
        let total_content = list_pad + entries_h + list_pad + fs * 3.0;
        let max_scroll = (total_content - list_h).max(0.0);
        if common::hit_test(cursor, [0.0, list_top, screen_w, list_h]) {
            self.scroll_offset -= input.scroll_delta * 20.0 * gs;
        }
        self.scroll_offset = self.scroll_offset.clamp(0.0, max_scroll);

        let list_left = common::gui_row_left(screen_w, ROW_W, gs);
        let ping_results = self.ping_results.read().clone();

        // Persist pinged protocols for joins before a ping completes.
        let mut protocol_changed = false;
        for server in &mut self.server_list.servers {
            if let Some(PingState::Success { protocol, .. }) = ping_results.get(&server.address)
                && server.protocol != Some(*protocol)
            {
                server.protocol = Some(*protocol);
                protocol_changed = true;
            }
        }
        if protocol_changed {
            self.server_list.save();
        }

        elements.push(MenuElement::ScissorPush {
            x: 0.0,
            y: list_top,
            w: screen_w,
            h: list_h,
        });

        let mut pending_swap: Option<(usize, usize)> = None;
        // Ping each entry the first frame its row is visible (absent =
        // INITIAL), deferred past the loop to keep the `servers` borrow off
        // `self.rt`.
        let mut to_ping: Vec<ServerEntry> = Vec::new();
        for (i, server) in self.server_list.servers.iter().enumerate() {
            let ey = list_top + list_pad + i as f32 * entry_h - self.scroll_offset;
            if ey + entry_h < list_top || ey > list_bottom {
                continue;
            }
            if !ping_results.contains_key(&server.address) {
                to_ping.push(server.clone());
            }

            let selected = self.selected_server == Some(i);
            let rect = [list_left, ey, row_w, entry_h];
            let hovered =
                common::hit_test(cursor, rect) && cursor.1 >= list_top && cursor.1 <= list_bottom;
            any_hovered |= hovered;

            if selected || hovered {
                elements.push(MenuElement::Rect {
                    x: rect[0],
                    y: rect[1],
                    w: rect[2],
                    h: rect[3],
                    corner_radius: 0.0,
                    color: if selected {
                        [1.0, 1.0, 1.0, 0.12]
                    } else {
                        [1.0, 1.0, 1.0, 0.04]
                    },
                });
            }
            if selected {
                push_outline(&mut elements, rect[0], rect[1], rect[2], rect[3], gs);
            }

            let icon_size = 32.0 * gs;
            let icon_pad = SERVER_ENTRY_PAD * gs;
            let icon_x = rect[0] + icon_pad;
            let icon_y = rect[1] + icon_pad;
            let text_x = icon_x + icon_size + 3.0 * gs;
            let name_y = icon_y + 1.0 * gs;

            elements.push(MenuElement::Favicon {
                x: icon_x,
                y: icon_y,
                size: icon_size,
                address: server.address.clone(),
            });

            let rel_x = cursor.0 - icon_x;
            let rel_y = cursor.1 - icon_y;
            let on_icon =
                hovered && rel_x >= 0.0 && rel_x < icon_size && rel_y >= 0.0 && rel_y < icon_size;
            let right_half = rel_x >= icon_size / 2.0;
            let top_left = !right_half && rel_y < icon_size / 2.0;
            let bottom_left = !right_half && rel_y >= icon_size / 2.0;

            if hovered {
                elements.push(MenuElement::Rect {
                    x: icon_x,
                    y: icon_y,
                    w: icon_size,
                    h: icon_size,
                    corner_radius: 0.0,
                    color: crate::ui::text::argb32(ICON_HOVER_FILL),
                });

                if on_icon {
                    let mut push_icon = |sprite| {
                        elements.push(MenuElement::Image {
                            x: icon_x,
                            y: icon_y,
                            w: icon_size,
                            h: icon_size,
                            sprite,
                            tint: WHITE,
                        });
                    };
                    push_icon(if right_half {
                        SpriteId::ServerJoinHighlighted
                    } else {
                        SpriteId::ServerJoin
                    });
                    if i > 0 {
                        push_icon(if top_left {
                            SpriteId::ServerMoveUpHighlighted
                        } else {
                            SpriteId::ServerMoveUp
                        });
                    }
                    if i < self.server_list.servers.len() - 1 {
                        push_icon(if bottom_left {
                            SpriteId::ServerMoveDownHighlighted
                        } else {
                            SpriteId::ServerMoveDown
                        });
                    }
                }
            }
            elements.push(MenuElement::Text {
                x: text_x,
                y: name_y,
                text: server.name.clone(),
                scale: fs,
                color: WHITE,
                centered: false,
            });

            let motd_y = icon_y + 12.0 * gs;
            push_server_status(
                &mut elements,
                &ping_results,
                &server.address,
                text_x,
                motd_y,
                &rect,
                fs,
                gs,
                cursor,
                screen_w,
                screen_h,
                text_width_fn,
            );

            if clicked && hovered {
                if on_icon && right_half {
                    action = MenuAction::Connect {
                        server: JoinedServer::from_entry(server),
                        username: self.username.clone(),
                        protocol: join_protocol(&ping_results, &server.address, server.protocol),
                    };
                } else if on_icon && top_left && i > 0 {
                    pending_swap = Some((i, i - 1));
                } else if on_icon && bottom_left && i < self.server_list.servers.len() - 1 {
                    pending_swap = Some((i, i + 1));
                } else {
                    let now = Instant::now();
                    let is_double = self.last_click_index == Some(i)
                        && now.duration_since(self.last_click_time).as_millis() < DOUBLE_CLICK_MS;

                    if is_double {
                        action = MenuAction::Connect {
                            server: JoinedServer::from_entry(server),
                            username: self.username.clone(),
                            protocol: join_protocol(
                                &ping_results,
                                &server.address,
                                server.protocol,
                            ),
                        };
                    } else {
                        self.selected_server = Some(i);
                        self.last_click_time = now;
                        self.last_click_index = Some(i);
                    }
                }
            }
        }

        if !to_ping.is_empty() {
            ping_all_servers(
                &self.rt,
                &to_ping,
                &self.ping_results,
                &self.ping_generation,
            );
        }

        if let Some((a, b)) = pending_swap {
            self.server_list.swap(a, b);
            self.selected_server = Some(b);
        }

        if self.server_list.servers.is_empty() {
            elements.push(MenuElement::Text {
                x: common::gui_half_width(screen_w, gs),
                y: list_top + 40.0 * gs,
                text: "No servers added".into(),
                scale: fs,
                color: COL_DIM,
                centered: true,
            });
        }

        let lan_y = list_top + list_pad + entries_h + list_pad - self.scroll_offset;
        let millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        elements.push(MenuElement::Text {
            x: common::gui_half_width(screen_w, gs),
            y: lan_y,
            text: "Scanning for games on your local network".into(),
            scale: fs,
            color: WHITE,
            centered: true,
        });
        let loading_dots = match (millis / 300) % 4 {
            0 => "O o o",
            1 => "o O o",
            2 => "o o O",
            _ => "o O o",
        };
        elements.push(MenuElement::Text {
            x: common::gui_half_width(screen_w, gs),
            y: lan_y + fs * 1.5,
            text: loading_dots.into(),
            scale: fs,
            color: COL_DIM,
            centered: true,
        });

        elements.push(MenuElement::ScissorPop);

        if max_scroll > 0.0 {
            let track_w = 6.0 * gs;
            let track_x = screen_w - track_w - 2.0 * gs;
            let thumb_frac = list_h / total_content;
            let thumb_h = (list_h * thumb_frac).max(8.0 * gs);
            let thumb_y = list_top + (self.scroll_offset / max_scroll) * (list_h - thumb_h);
            elements.push(MenuElement::NineSlice {
                x: track_x,
                y: list_top,
                w: track_w,
                h: list_h,
                sprite: SpriteId::ScrollerBackground,
                border: gs,
                tint: WHITE,
            });
            elements.push(MenuElement::NineSlice {
                x: track_x,
                y: thumb_y,
                w: track_w,
                h: thumb_h,
                sprite: SpriteId::Scroller,
                border: gs,
                tint: WHITE,
            });
        }

        let has_sel = self.selected_server.is_some();
        let buttons_h = btn_h * 2.0 + gap;
        let footer_pad = (footer_h - buttons_h) / 2.0;
        let footer_y = list_bottom + footer_pad;

        let row1_w = top_w * 3.0 + gap * 2.0;
        let row1_x = common::gui_centered(screen_w, row1_w / gs, gs);

        // Prefill geometry for the edit forms opened from these buttons.
        let form_inner = (FORM_W - FIELD_TEXT_PAD) * gs;
        let wf = |s: &str| text_width_fn(s, fs);

        self.focus_advance(input);
        let mut ctx = self.make_focus_ctx(input);

        if push_button_f(
            &mut elements,
            &mut ctx,
            &mut any_hovered,
            cursor,
            clicked,
            row1_x,
            footer_y,
            top_w,
            btn_h,
            gs,
            "Join Server",
            has_sel,
        ) && let Some(idx) = self.selected_server
            && let Some(server) = self.server_list.servers.get(idx)
        {
            action = MenuAction::Connect {
                server: JoinedServer::from_entry(server),
                username: self.username.clone(),
                protocol: join_protocol(&ping_results, &server.address, server.protocol),
            };
        }
        if push_button_f(
            &mut elements,
            &mut ctx,
            &mut any_hovered,
            cursor,
            clicked,
            row1_x + top_w + gap,
            footer_y,
            top_w,
            btn_h,
            gs,
            "Direct Connection",
            true,
        ) {
            self.edit_address
                .set_value(&self.options.last_server, form_inner, &wf);
            self.set_screen(Screen::DirectConnect, key_bindings);
            self.focused_field = Some(0);
            self.edit_address.set_focused(true);
        }
        if push_button_f(
            &mut elements,
            &mut ctx,
            &mut any_hovered,
            cursor,
            clicked,
            row1_x + (top_w + gap) * 2.0,
            footer_y,
            top_w,
            btn_h,
            gs,
            "Add Server",
            true,
        ) {
            self.edit_name.clear();
            self.edit_address.clear();
            self.edit_pack_status = ServerPackStatus::default();
            self.set_screen(Screen::AddServer, key_bindings);
            self.focused_field = Some(0);
            self.edit_name.set_focused(true);
        }

        let row2_y = footer_y + btn_h + gap;
        let row2_w = bot_w * 4.0 + gap * 3.0;
        let row2_x = common::gui_centered(screen_w, row2_w / gs, gs);

        if push_button_f(
            &mut elements,
            &mut ctx,
            &mut any_hovered,
            cursor,
            clicked,
            row2_x,
            row2_y,
            bot_w,
            btn_h,
            gs,
            "Edit",
            has_sel,
        ) && let Some(idx) = self.selected_server
            && let Some(server) = self.server_list.servers.get(idx)
        {
            self.edit_name.set_value(&server.name, form_inner, &wf);
            self.edit_address
                .set_value(&server.address, form_inner, &wf);
            self.edit_pack_status = ServerPackStatus::from_accept_textures(server.accept_textures);
            self.set_screen(Screen::EditServer(idx), key_bindings);
            self.focused_field = Some(0);
            self.edit_name.set_focused(true);
        }
        if push_button_f(
            &mut elements,
            &mut ctx,
            &mut any_hovered,
            cursor,
            clicked,
            row2_x + bot_w + gap,
            row2_y,
            bot_w,
            btn_h,
            gs,
            "Delete",
            has_sel,
        ) && let Some(idx) = self.selected_server
        {
            self.set_screen(Screen::ConfirmDelete(idx), key_bindings);
        }
        if push_button_f(
            &mut elements,
            &mut ctx,
            &mut any_hovered,
            cursor,
            clicked,
            row2_x + (bot_w + gap) * 2.0,
            row2_y,
            bot_w,
            btn_h,
            gs,
            "Refresh",
            true,
        ) {
            self.refresh_servers();
        }
        if push_button_f(
            &mut elements,
            &mut ctx,
            &mut any_hovered,
            cursor,
            clicked,
            row2_x + (bot_w + gap) * 3.0,
            row2_y,
            bot_w,
            btn_h,
            gs,
            "Back",
            true,
        ) {
            self.set_screen(Screen::Main, key_bindings);
        }

        self.finish_focus(&ctx);

        push_bottom_text(
            &mut elements,
            screen_w,
            screen_h,
            gs,
            &self.version,
            text_width_fn,
        );
        MainMenuResult {
            elements,
            action,
            cursor_pointer: any_hovered,
            clicked_button: (input.clicked && any_hovered) || ctx.fired,
        }
    }

    pub(super) fn build_confirm_delete(
        &mut self,
        screen_w: f32,
        screen_h: f32,
        input: &MenuInput,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let Screen::ConfirmDelete(idx) = self.screen else {
            return empty_result();
        };
        let warning = self
            .server_list
            .servers
            .get(idx)
            .map(|s| format!("'{}' will be lost forever! (A long time!)", s.name))
            .unwrap_or_default();
        let (result, choice) = self.build_confirm(
            screen_w,
            screen_h,
            input,
            text_width_fn,
            "Are you sure you want to remove this server?",
            &warning,
            "Delete",
        );
        if choice == Some(true) {
            self.server_list.remove(idx);
            self.selected_server = None;
        }
        if choice.is_some() {
            self.set_screen(Screen::ServerList, key_bindings);
        }
        result
    }

    /// Vanilla `DirectJoinServerScreen.removed`: the address is kept and saved
    /// however the screen closes.
    fn close_direct_connect(&mut self, key_bindings: &KeyBindings) {
        self.options.last_server = self.edit_address.value().to_string();
        self.save_settings(key_bindings);
    }

    pub(super) fn build_direct_connect(
        &mut self,
        screen_w: f32,
        screen_h: f32,
        input: &MenuInput,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let gs = self.gui_scale(screen_w, screen_h);
        let fs = common::FONT_SIZE * gs;
        let form_w = FORM_W * gs;
        let btn_h = common::BTN_H * gs;
        let field_h = FIELD_H * gs;
        let cursor = input.cursor;
        let clicked = input.clicked;

        if input.escape {
            self.close_direct_connect(key_bindings);
            self.set_screen(Screen::ServerList, key_bindings);
            return empty_result();
        }

        self.cycle_fields(input, 1);

        let mut elements = vec![MenuElement::BlurBackground];
        let mut action = MenuAction::None;
        let mut any_hovered = false;

        let cx = common::gui_half_width(screen_w, gs);
        let form_x = cx - form_w / 2.0;
        // `DirectJoinServerScreen.init` and `extractRenderState`.
        let quarter = common::gui_quarter_height(screen_h, gs);

        elements.push(MenuElement::Text {
            x: cx,
            y: 20.0 * gs,
            text: "Direct Connection".into(),
            scale: fs,
            color: WHITE,
            centered: true,
        });
        elements.push(MenuElement::Text {
            x: form_x + gs,
            y: 100.0 * gs,
            text: "Server Address".into(),
            scale: fs,
            color: common::LIGHT_GRAY,
            centered: false,
        });

        self.text_field(
            &mut elements,
            TextTarget::EditAddress,
            0,
            input,
            form_x,
            116.0 * gs,
            form_w,
            field_h,
            fs,
            gs,
            text_width_fn,
        );

        let address = self.edit_address.value().to_string();
        let valid = is_valid_address(&address);
        let enter_submit = input.enter && valid;

        if (push_button(
            &mut elements,
            &mut any_hovered,
            cursor,
            form_x,
            quarter + 108.0 * gs,
            form_w,
            btn_h,
            gs,
            "Join Server",
            valid,
        ) && clicked)
            || enter_submit
        {
            self.close_direct_connect(key_bindings);
            let saved = self.saved_entry(&address);
            action = MenuAction::Connect {
                server: joined_server(saved, &address),
                username: self.username.clone(),
                protocol: join_protocol(
                    &self.ping_results.read(),
                    &address,
                    saved.and_then(|entry| entry.protocol),
                ),
            };
        }
        if push_button(
            &mut elements,
            &mut any_hovered,
            cursor,
            form_x,
            quarter + 132.0 * gs,
            form_w,
            btn_h,
            gs,
            "Cancel",
            true,
        ) && clicked
        {
            self.close_direct_connect(key_bindings);
            self.set_screen(Screen::ServerList, key_bindings);
        }

        MainMenuResult {
            elements,
            action,
            cursor_pointer: any_hovered,
            clicked_button: input.clicked && any_hovered,
        }
    }

    pub(super) fn build_edit_server(
        &mut self,
        screen_w: f32,
        screen_h: f32,
        input: &MenuInput,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let gs = self.gui_scale(screen_w, screen_h);
        let fs = common::FONT_SIZE * gs;
        let form_w = FORM_W * gs;
        let btn_h = common::BTN_H * gs;
        let field_h = FIELD_H * gs;
        let cursor = input.cursor;
        let clicked = input.clicked;

        if input.escape {
            self.set_screen(Screen::ServerList, key_bindings);
            return empty_result();
        }

        self.cycle_fields(input, 2);

        let mut elements = vec![MenuElement::BlurBackground];
        let mut any_hovered = false;

        // Vanilla `ManageServerScreen.init`, in gui units from the top.
        let tr = |key: &'static str| crate::lang::translate(key).unwrap_or(key);
        let cx = common::gui_half_width(screen_w, gs);
        let form_x = cx - form_w / 2.0;
        let quarter = common::gui_quarter_height(screen_h, gs);
        let title = match self.screen {
            Screen::EditServer(_) => "manageServer.edit.title",
            _ => "manageServer.add.title",
        };
        elements.push(MenuElement::Text {
            x: cx,
            y: 17.0 * gs,
            text: tr(title).into(),
            scale: fs,
            color: WHITE,
            centered: true,
        });
        for (key, y) in [
            ("manageServer.enterName", 53.0),
            ("manageServer.enterIp", 94.0),
        ] {
            elements.push(MenuElement::Text {
                x: form_x + gs,
                y: y * gs,
                text: tr(key).into(),
                scale: fs,
                color: common::rgb(0xA0A0A0),
                centered: false,
            });
        }
        for (target, index, y) in [
            (TextTarget::EditName, 0, 66.0),
            (TextTarget::EditAddress, 1, 106.0),
        ] {
            self.text_field(
                &mut elements,
                target,
                index,
                input,
                form_x,
                y * gs,
                form_w,
                field_h,
                fs,
                gs,
                text_width_fn,
            );
        }

        let pack_label = format!(
            "{}: {}",
            tr("manageServer.resourcePack"),
            tr(self.edit_pack_status.lang_key())
        );
        let pack_hovered = push_button(
            &mut elements,
            &mut any_hovered,
            cursor,
            form_x,
            quarter + 72.0 * gs,
            form_w,
            btn_h,
            gs,
            &pack_label,
            true,
        );
        // `CycleButton`: shift-click and scrolling up cycle backwards.
        if pack_hovered && (clicked || input.scroll_delta != 0.0) {
            let forward = if clicked {
                !input.shift
            } else {
                input.scroll_delta < 0.0
            };
            self.edit_pack_status = self.edit_pack_status.cycle(forward);
        }

        let name_val = self.edit_name.value().to_string();
        let address = self.edit_address.value().to_string();
        let valid = is_valid_address(&address);
        if push_button(
            &mut elements,
            &mut any_hovered,
            cursor,
            form_x,
            quarter + (96.0 + 18.0) * gs,
            form_w,
            btn_h,
            gs,
            tr("gui.done"),
            valid,
        ) && clicked
        {
            let name = if name_val.is_empty() {
                default_server_name().to_owned()
            } else {
                name_val.clone()
            };
            let mut entry = ServerEntry {
                name,
                address: address.clone(),
                protocol: None,
                accept_textures: self.edit_pack_status.accept_textures(),
                extra: Default::default(),
            };
            if let Screen::EditServer(idx) = self.screen {
                if let Some(old) = self.server_list.servers.get(idx) {
                    entry.extra = old.extra.clone();
                    // The pinged protocol stays valid while the address does.
                    if old.address == entry.address {
                        entry.protocol = old.protocol;
                    }
                }
                self.server_list.update(idx, entry);
            } else {
                self.server_list.add(entry);
            }
            // Absent from the results map, so it pings on draw back on the
            // list.
            self.set_screen(Screen::ServerList, key_bindings);
        }
        if push_button(
            &mut elements,
            &mut any_hovered,
            cursor,
            form_x,
            quarter + (120.0 + 18.0) * gs,
            form_w,
            btn_h,
            gs,
            tr("gui.cancel"),
            true,
        ) && clicked
        {
            self.set_screen(Screen::ServerList, key_bindings);
        }

        push_bottom_text(
            &mut elements,
            screen_w,
            screen_h,
            gs,
            &self.version,
            text_width_fn,
        );
        MainMenuResult {
            elements,
            action: MenuAction::None,
            cursor_pointer: any_hovered,
            clicked_button: input.clicked && any_hovered,
        }
    }

    fn field_mut(&mut self, target: TextTarget) -> &mut TextFieldState {
        match target {
            TextTarget::EditName => &mut self.edit_name,
            TextTarget::EditAddress => &mut self.edit_address,
            TextTarget::PackSearch => &mut self.pack_search,
            TextTarget::DebugSearch => &mut self.debug_search,
            TextTarget::AddFriend => &mut self.add_friend_name,
            TextTarget::WorldSearch => &mut self.world_search,
            TextTarget::WorldName => &mut self.world_name,
            TextTarget::WorldSeed => &mut self.world_seed,
        }
    }

    fn field_ref(&self, target: TextTarget) -> &TextFieldState {
        match target {
            TextTarget::EditName => &self.edit_name,
            TextTarget::EditAddress => &self.edit_address,
            TextTarget::PackSearch => &self.pack_search,
            TextTarget::DebugSearch => &self.debug_search,
            TextTarget::AddFriend => &self.add_friend_name,
            TextTarget::WorldSearch => &self.world_search,
            TextTarget::WorldName => &self.world_name,
            TextTarget::WorldSeed => &self.world_seed,
        }
    }

    /// The backing text field for a form field index on the current screen.
    fn focus_target(&self, field_idx: u8) -> Option<TextTarget> {
        match (&self.screen, field_idx) {
            (Screen::AddServer | Screen::EditServer(_), 0) => Some(TextTarget::EditName),
            (Screen::AddServer | Screen::EditServer(_), 1) => Some(TextTarget::EditAddress),
            (Screen::DirectConnect, 0) => Some(TextTarget::EditAddress),
            (Screen::OptionsResourcePacks, 0) => Some(TextTarget::PackSearch),
            (Screen::DebugOptions, 0) => Some(TextTarget::DebugSearch),
            (Screen::Friends, 0) => Some(TextTarget::AddFriend),
            (Screen::WorldList, 0) => Some(TextTarget::WorldSearch),
            (Screen::CreateWorld, 0) => Some(self.create.field_target()?),
            (Screen::EditWorld(_), 0) => Some(TextTarget::WorldName),
            _ => None,
        }
    }

    /// Tab / Shift+Tab cycle keyboard focus between a form's `field_count` text
    /// fields (vanilla `changeFocus`). Sub-1000 forms don't unify buttons into
    /// this ring yet.
    // TODO: fold form buttons into the focus ring so Tab moves field->button
    // like vanilla TabNavigation.
    pub(super) fn cycle_fields(&mut self, input: &MenuInput, field_count: u8) {
        if !input.tab {
            return;
        }
        self.unfocus_current_field();
        let next = helpers::step_ring(
            self.focused_field.map(usize::from),
            field_count as usize,
            input.shift,
        ) as u8;
        self.focused_field = Some(next);
        self.last_field_click = None;
        if let Some(t) = self.focus_target(next) {
            self.field_mut(t).set_focused(true);
        }
    }

    fn unfocus_current_field(&mut self) {
        if let Some(t) = self.focused_field.and_then(|i| self.focus_target(i)) {
            self.field_mut(t).set_focused(false);
        }
    }

    /// Handle the pointer, feed the keyboard event stream, then render one text
    /// field. Input and rendering share the same `inner_w`, so the horizontal
    /// scroll (`display_pos`) stays consistent.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn text_field(
        &mut self,
        elements: &mut Vec<MenuElement>,
        target: TextTarget,
        field_idx: u8,
        input: &MenuInput,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        fs: f32,
        gs: f32,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
    ) {
        let pad = 4.0 * gs;
        let inner_w = w - pad * 2.0;
        let text_x = x + pad;
        let wf = |s: &str| text_width_fn(s, fs);
        let hit = common::hit_test(input.cursor, [x, y, w, h]);
        // Vanilla `findClickedPositionInText` floors the mouse x first.
        let rel_x = input.cursor.0.floor() - text_x;

        if input.clicked && hit {
            let now = Instant::now();
            let is_double = self.last_field_click == Some(field_idx)
                && now.duration_since(self.last_field_click_time).as_millis() < DOUBLE_CLICK_MS;
            let was_focused = self.focused_field == Some(field_idx);
            if !was_focused {
                self.unfocus_current_field();
            }
            self.focused_field = Some(field_idx);
            self.last_field_click = Some(field_idx);
            self.last_field_click_time = now;
            let f = self.field_mut(target);
            if !was_focused {
                f.set_focused(true);
            }
            let pos = f.pos_from_click(rel_x, inner_w, &wf);
            if is_double {
                // Vanilla double-click selects the word (not the whole field).
                f.select_word_at(pos, inner_w, &wf);
            } else {
                f.on_click(pos, input.shift, inner_w, &wf);
            }
        } else if cfg!(mobile) && input.clicked && self.focused_field == Some(field_idx) {
            // Pomme-only: a tap off the field hides the soft keyboard. Vanilla
            // keeps focus through a click on empty space.
            // TODO: a clicked button takes focus in vanilla; Pomme's buttons
            // can't hold it yet, so the field keeps it on desktop.
            self.unfocus_current_field();
            self.focused_field = None;
        } else if self.focused_field == Some(field_idx) && input.mouse_held && !input.clicked {
            let f = self.field_mut(target);
            let pos = f.pos_from_click(rel_x, inner_w, &wf);
            f.on_drag(pos, inner_w, &wf);
        }

        if self.focused_field == Some(field_idx) {
            self.apply_text_events(target, field_idx, input, inner_w, &wf);
        }

        let focused = self.focused_field == Some(field_idx);
        push_text_field(
            elements,
            x,
            y,
            w,
            h,
            fs,
            gs,
            self.field_ref(target),
            focused,
            text_width_fn,
        );
    }

    /// Feed the frame's key/char events to the focused field, snapshotting for
    /// the pomme-only Ctrl+Z undo stack.
    fn apply_text_events(
        &mut self,
        target: TextTarget,
        field_idx: u8,
        input: &MenuInput,
        inner_w: f32,
        wf: &dyn Fn(&str) -> f32,
    ) {
        // Ctrl+Z: pomme extra (vanilla EditBox has no undo). Intercept before
        // the field sees the stream.
        let undo = input.events.iter().any(|e| {
            matches!(
                e,
                TextInputEvent::Key { code: KeyCode::KeyZ, mods }
                    if mods.edit_shortcut() && !mods.shift
            )
        });
        if undo {
            if let Some(pos) = self
                .field_undo_stack
                .iter()
                .rposition(|(f, _)| *f == field_idx)
            {
                let (_, prev) = self.field_undo_stack.remove(pos);
                self.field_mut(target).set_value(&prev, inner_w, wf);
            }
            return;
        }
        if input.events.is_empty() {
            return;
        }
        let before = self.field_mut(target).value().to_string();
        {
            let mut clipboard = SystemClipboard;
            let f = self.field_mut(target);
            for ev in &input.events {
                f.handle(ev, &mut clipboard, inner_w, wf);
            }
        }
        if self.field_mut(target).value() != before {
            push_undo(&mut self.field_undo_stack, field_idx, before);
        }
    }

    /// Vanilla `DisconnectedScreen`: a vertical layout centred on the screen,
    /// holding the title and the reason (wrapped to `width - 50`, centred),
    /// each padded 10, then the back button padded 2.
    pub(super) fn build_disconnected(
        &mut self,
        screen_w: f32,
        screen_h: f32,
        input: &MenuInput,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let Disconnection {
            title,
            reason,
            button,
            back,
        } = match &self.screen {
            Screen::Disconnected(disconnection) => disconnection.clone(),
            _ => return empty_result(),
        };

        let gs = self.gui_scale(screen_w, screen_h);
        let fs = common::FONT_SIZE * gs;
        let line_h = common::LINE_HEIGHT as f32 * gs;
        let btn_w = 200.0 * gs;
        let btn_h = common::BTN_H * gs;
        let (text_pad, btn_pad) = (10.0 * gs, 2.0 * gs);

        let max_w = (common::gui_size(screen_w, gs) - 50.0) * gs;
        let lines = crate::ui::text::wrap_plain(&reason, max_w, |ch| {
            text_width_fn(ch.encode_utf8(&mut [0; 4]), fs)
        });
        let reason_h = lines.len() as f32 * line_h;
        let total_h = line_h + reason_h + btn_h + 4.0 * text_pad + 2.0 * btn_pad;
        let top = common::gui_centered(screen_h, total_h / gs, gs);
        let cx = common::gui_half_width(screen_w, gs);

        let mut elements = vec![MenuElement::BlurBackground];
        let mut any_hovered = false;
        let mut text = |text: String, y: f32| {
            elements.push(MenuElement::Text {
                x: cx,
                y,
                text,
                scale: fs,
                color: common::WHITE,
                centered: true,
            })
        };
        let title_y = top + text_pad;
        text(title.into(), title_y);
        let reason_y = title_y + line_h + 2.0 * text_pad;
        for (i, line) in lines.into_iter().enumerate() {
            text(line, reason_y + i as f32 * line_h);
        }

        let btn_y = reason_y + reason_h + text_pad + btn_pad;
        self.focus_advance(input);
        let mut ctx = self.make_focus_ctx(input);
        if push_button_f(
            &mut elements,
            &mut ctx,
            &mut any_hovered,
            input.cursor,
            input.clicked,
            common::gui_centered(screen_w, btn_w / gs, gs),
            btn_y,
            btn_w,
            btn_h,
            gs,
            button,
            true,
        ) {
            self.set_screen(back.screen(), key_bindings);
        }
        self.finish_focus(&ctx);

        MainMenuResult {
            elements,
            action: MenuAction::None,
            cursor_pointer: any_hovered,
            clicked_button: (input.clicked && any_hovered) || ctx.fired,
        }
    }
}

const UNDO_STACK_LIMIT: usize = 50;

#[derive(Clone, Copy)]
pub(super) enum TextTarget {
    EditName,
    EditAddress,
    PackSearch,
    DebugSearch,
    AddFriend,
    WorldSearch,
    WorldName,
    WorldSeed,
}

fn push_undo(stack: &mut Vec<(u8, String)>, field_idx: u8, prev: String) {
    if stack.len() >= UNDO_STACK_LIMIT {
        stack.remove(0);
    }
    stack.push((field_idx, prev));
}

pub(super) fn write_clipboard(text: &str) -> bool {
    crate::ui::common::set_clipboard(text)
}

/// `entry` as the server a join targets, or a fresh one at `address`.
fn joined_server(entry: Option<&ServerEntry>, address: &str) -> JoinedServer {
    entry.map_or_else(
        || JoinedServer::unlisted(address.to_owned()),
        JoinedServer::from_entry,
    )
}

/// The protocol to join `address` with: the completed ping's, else the
/// persisted one, so the join skips the wire-version probe when possible.
pub(super) fn join_protocol(
    ping_results: &std::collections::HashMap<String, PingState>,
    address: &str,
    persisted: Option<i32>,
) -> Option<i32> {
    match ping_results.get(address) {
        Some(PingState::Success { protocol, .. }) => Some(*protocol),
        _ => persisted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_direct_connect_address_survives_escape_and_a_restart() {
        let dir = std::env::temp_dir().join(format!("pomme-last-server-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu(dir.to_str().unwrap(), &mut key_bindings);
        menu.set_screen(Screen::DirectConnect, &key_bindings);
        menu.edit_address
            .set_value("play.example.net", 1000.0, &|text| text.len() as f32);
        let escape = MenuInput {
            escape: true,
            ..MenuInput::default()
        };
        menu.build(1280.0, 720.0, &escape, &mut key_bindings, |text, _| {
            text.len() as f32
        });

        let reopened = test_menu(dir.to_str().unwrap(), &mut key_bindings);
        assert_eq!(reopened.options.last_server, "play.example.net");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_disconnected_button_returns_where_its_cause_says() {
        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu("pomme-disconnect-back-test", &mut key_bindings);
        let width = |text: &str, scale: f32| text.chars().count() as f32 * scale * 2.0;
        let cases = [
            (
                Disconnection::lost("Server closed".into(), false),
                "Connection Lost",
                TO_SERVER_LIST,
                DisconnectBack::ServerList,
            ),
            (
                Disconnection::lost("Server closed".into(), true),
                "Connection Lost",
                TO_SERVER_LIST,
                DisconnectBack::Title,
            ),
            (
                Disconnection::connect_failed("Connection refused".into(), false),
                "Failed to connect to the server",
                TO_SERVER_LIST,
                DisconnectBack::ServerList,
            ),
            (
                Disconnection::world("No such world".into(), true),
                "Failed to Quick Play",
                "Back to World List",
                DisconnectBack::WorldList,
            ),
            (
                Disconnection::world("No such world".into(), false),
                "Failed to access world",
                "Back to World List",
                DisconnectBack::WorldList,
            ),
        ];
        for (disconnection, title, button, back) in cases {
            menu.show_disconnect(disconnection, &key_bindings);
            let texts = |menu: &mut MainMenu, key_bindings: &mut KeyBindings, input: &MenuInput| {
                menu.build(1280.0, 720.0, input, key_bindings, width)
                    .elements
                    .into_iter()
                    .filter_map(|e| match e {
                        MenuElement::Text { text, x, y, .. } => Some((text, x, y)),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            };
            let shown = texts(&mut menu, &mut key_bindings, &MenuInput::default());
            assert!(shown.iter().any(|(text, ..)| text == title), "{title}");
            let (_, x, y) = shown
                .iter()
                .find(|(text, ..)| text == button)
                .unwrap_or_else(|| panic!("no {button} button"));
            let click = MenuInput {
                cursor: (*x, *y),
                clicked: true,
                ..MenuInput::default()
            };
            texts(&mut menu, &mut key_bindings, &click);
            assert_eq!(
                std::mem::discriminant(&menu.screen),
                std::mem::discriminant(&back.screen()),
                "{title}"
            );
        }
    }

    #[test]
    fn a_long_disconnect_reason_wraps_inside_the_screen() {
        const W: f32 = 1280.0;
        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu("pomme-disconnect-wrap-test", &mut key_bindings);
        let reason =
            "Connection failed: server requires authentication but no access token was available";
        menu.show_disconnect(Disconnection::lost(reason.into(), false), &key_bindings);
        let width = |text: &str, scale: f32| text.chars().count() as f32 * scale * 2.0;
        let result = menu.build(W, 720.0, &MenuInput::default(), &mut key_bindings, width);
        let gs = menu.gui_scale(W, 720.0);
        let lines: Vec<&str> = result
            .elements
            .iter()
            .filter_map(|e| match e {
                MenuElement::Text { text, .. }
                    if text != "Connection Lost" && text != TO_SERVER_LIST =>
                {
                    Some(text.as_str())
                }
                _ => None,
            })
            .collect();
        assert!(lines.len() > 1, "the reason wraps: {lines:?}");
        let max = (W / gs - 50.0) * gs;
        for line in &lines {
            assert!(
                width(line, common::FONT_SIZE * gs) <= max,
                "{line:?} overflows"
            );
        }
        assert_eq!(lines.join(" "), reason);
    }
}
