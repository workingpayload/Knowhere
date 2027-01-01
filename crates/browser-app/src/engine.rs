use super::{
    checkpoint,
    commands::{self, active},
    destination, downloads, find, hang, library, panel, permissions, shield, sleep, state, toolbar,
    ui, upgrade,
};
use browser_core::{Action, Command, Destination, Event, Security, TabId, WebAddress};
use browser_privacy::Dns;
use cef::*;

/// ERR_NAME_NOT_RESOLVED
const NO_NAME: i32 = -105;

pub fn dispatch(window: &Window, action: Action<'_>) {
    let Some(view) = ui::viewport() else {
        return;
    };
    let Some(browser) = view.browser() else {
        return;
    };
    let typed = match action {
        Action::Submit(text) => text.trim().to_lowercase(),
        _ => String::new(),
    };
    let command = state(|s| {
        s.tabs
            .active
            .and_then(|id| s.tabs.get(id))
            .map(|tab| s.navigation.command(action, &tab.page))
    });
    let Some(command) = command else { return };
    let private = active(|t| t.private).unwrap_or(false);
    match command {
        Err(_) => ui::invalid(window),
        Ok(None) => (),
        Ok(Some(command)) => {
            view.request_focus();
            // "example.com" was entered, and HTTPS is only our first try.
            if let (Some(id), Command::Load(Destination::Web(url))) =
                (state(|s| s.tabs.active), &command)
                && !typed.contains("://")
                && typed.starts_with(url.host())
            {
                upgrade::guessed(id, url);
            }
            if let Some(id) = state(|s| s.tabs.active).filter(|id| shield::opening(*id)) {
                if let Command::Load(dest) = &command {
                    shield::retarget(id, &destination(dest, private));
                }
                return;
            }
            match command {
                Command::Load(dest) => {
                    if let Some(frame) = browser.main_frame() {
                        frame
                            .load_url(Some(&CefString::from(destination(&dest, private).as_str())));
                    }
                }
                Command::Back => browser.go_back(),
                Command::Forward => browser.go_forward(),
                Command::Stop => browser.stop_load(),
                Command::Reload => browser.reload(),
            }
        }
    }
}

fn emit(id: TabId, event: Event) {
    let address_changed = matches!(event, Event::AddressChanged(_));
    let loaded = matches!(event, Event::LoadingChanged { loading: false, .. });
    let titled = matches!(event, Event::TitleChanged(_));
    state(|s| {
        if let Some(tab) = s.tabs.get_mut(id) {
            if matches!(event, Event::NavigationStarted) {
                s.icons.remove(&id);
            }
            tab.page.apply(event);
            // Pages restored from the back-forward cache do not announce their
            // icon again.
            if loaded
                && tab.page.error_code.is_none()
                && !s.icons.contains_key(&id)
                && let Some((_, icon)) = s
                    .past_icons
                    .get(&id)
                    .and_then(|past| past.iter().find(|(url, _)| *url == tab.page.address))
            {
                s.icons.insert(id, icon.clone());
            }
        }
    });
    if address_changed {
        checkpoint();
    }
    if address_changed || loaded || titled {
        library::seen(id, titled);
    }
    if address_changed || loaded {
        reveal(id, loaded);
    }
    if loaded {
        // It may come from the history and the tabs have moved since then.
        align_start(id);
    }
    ui::changed(id, address_changed);
}

/// The view of a new tab appears together with its page.
fn reveal(id: TabId, loaded: bool) {
    let view = state(|s| {
        let tab = s.tabs.get(id)?;
        let ready = loaded || !s.start.contains(&tab.page.address);
        s.views.get(&id).filter(|_| ready).cloned()
    });
    if let Some(view) = view
        && view.is_visible() == 0
    {
        view.set_visible(1);
        if let Some(cell) = view.parent_view() {
            cell.invalidate_layout();
        }
    }
}

/// The light of a start page depends on where the tabs are.
pub fn align_start(id: TabId) {
    let view = state(|s| {
        let tab = s.tabs.get(id)?;
        let view = s
            .views
            .get(&id)
            .filter(|_| s.start.contains(&tab.page.address));
        Some((view.cloned()?, s.prefs.vertical_tabs))
    });
    let Some((view, side)) = view else { return };
    if let Some(frame) = view.browser().and_then(|b| b.main_frame()) {
        let code = format!("document.documentElement.classList.toggle('side', {side})");
        frame.execute_java_script(Some(&CefString::from(code.as_str())), None, 0);
    }
}

/// The buttons of the start page.
fn start_command(url: &str) -> Option<i32> {
    match url.strip_prefix("knowhere:")?.trim_end_matches('?') {
        "bookmarks" => Some(commands::BOOKMARKS),
        "history" => Some(commands::HISTORY),
        "search" => Some(commands::ADDRESS),
        "downloads" => Some(commands::DOWNLOADS),
        "private" => Some(commands::NEW_PRIVATE),
        _ => None,
    }
}

fn security(id: TabId, browser: &Browser) -> Security {
    let Some(entry) = browser.host().and_then(|h| h.visible_navigation_entry()) else {
        return Security::Unknown;
    };
    let url = CefString::from(&entry.url()).to_string();
    if !state(|s| {
        s.tabs.get(id).is_some_and(|t| {
            t.page.address == url && t.page.error_code.is_none() && !t.page.loading
        })
    }) {
        return Security::Unknown;
    }
    if url.starts_with("http://") {
        return Security::Insecure;
    }
    if !url.starts_with("https://") {
        return Security::Unknown;
    }
    let Some(ssl) = entry.sslstatus() else {
        return Security::Unknown;
    };
    if ssl.is_secure_connection() != 0
        && is_cert_status_error(ssl.cert_status()) == 0
        && ssl.x509_certificate().is_some()
        && ssl.content_status() == SslContentStatus::NORMAL_CONTENT
    {
        Security::Verified
    } else {
        Security::Insecure
    }
}

wrap_client! {
    pub struct Callbacks { id: TabId, private: bool }
    impl Client {
        fn context_menu_handler(&self) -> Option<ContextMenuHandler> {
            Some(Menus::new())
        }
        fn audio_handler(&self) -> Option<AudioHandler> {
            Some(sleep::Sound::new(self.id))
        }
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(Display::new(self.id))
        }
        fn download_handler(&self) -> Option<DownloadHandler> {
            Some(downloads::Handler::new(self.id))
        }
        fn focus_handler(&self) -> Option<FocusHandler> {
            Some(Focus::new(self.id))
        }
        fn find_handler(&self) -> Option<FindHandler> {
            Some(find::Found::new(self.id))
        }
        fn load_handler(&self) -> Option<LoadHandler> {
            Some(Loads::new(self.id))
        }
        fn jsdialog_handler(&self) -> Option<JsdialogHandler> {
            Some(Dialogs::new(self.id))
        }
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(TabLife::new(self.id))
        }
        fn permission_handler(&self) -> Option<PermissionHandler> {
            Some(permissions::Handler::new(self.id))
        }
        fn request_handler(&self) -> Option<RequestHandler> {
            Some(Requests::new(self.id, self.private))
        }
    }
}

wrap_context_menu_handler! {
    struct Menus {}
    impl ContextMenuHandler {
        fn on_before_context_menu(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _params: Option<&mut ContextMenuParams>,
            model: Option<&mut MenuModel>,
        ) {
            // It writes the page to a file for another program, also in private
            // tabs, and nobody deletes that file.
            if let Some(model) = model {
                model.remove(sys::cef_menu_id_t::MENU_ID_VIEW_SOURCE as i32);
            }
        }
    }
}

wrap_focus_handler! {
    struct Focus { id: TabId }
    impl FocusHandler {
        // In the split screen, a click into the other page selects its tab.
        fn on_got_focus(&self, _browser: Option<&mut Browser>) {
            ui::post(ui::Cmd::Focused(self.id));
        }
    }
}

wrap_display_handler! {
    struct Display { id: TabId }
    impl DisplayHandler {
        fn on_media_access_change(&self, _browser: Option<&mut Browser>, video: i32, audio: i32) {
            sleep::capturing(self.id, video != 0 || audio != 0);
        }
        fn on_address_change(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            url: Option<&CefString>,
        ) {
            if let (Some(b), Some(f), Some(url)) = (browser, frame, url)
                && f.is_main() != 0
                && !shield::opening(self.id)
            {
                shield::moved(self.id, &url.to_string());
                emit(self.id, Event::AddressChanged(url.to_string()));
                emit(self.id, Event::SecurityChanged(security(self.id, b)));
            }
        }
        fn on_title_change(&self, browser: Option<&mut Browser>, title: Option<&CefString>) {
            if let (Some(_), Some(title)) = (browser, title)
                && !shield::opening(self.id)
            {
                emit(self.id, Event::TitleChanged(title.to_string()));
            }
        }
        fn on_loading_progress_change(&self, _browser: Option<&mut Browser>, progress: f64) {
            toolbar::show_progress(self.id, progress as f32);
        }
        fn on_favicon_urlchange(
            &self,
            browser: Option<&mut Browser>,
            urls: Option<&mut CefStringList>,
        ) {
            if let (Some(b), Some(urls)) = (browser, urls) {
                let url = std::mem::take(urls).into_iter()
                    .find(|u| WebAddress::parse(u).is_ok());
                if let Some(url) = url {
                    emit(self.id, Event::FaviconChanged(url.clone()));
                    if let Some(host) = b.host() {
                        host.download_image(Some(&CefString::from(url.as_str())), 1, 16, 0,
                            Some(&mut Icon::new(self.id, url)));
                    }
                }
            }
        }
    }
}

wrap_load_handler! {
    struct Loads { id: TabId }
    impl LoadHandler {
        fn on_loading_state_change(
            &self,
            browser: Option<&mut Browser>,
            loading: i32,
            back: i32,
            forward: i32,
        ) {
            if shield::opening(self.id) {
                if loading == 0 {
                    ui::post(ui::Cmd::BlankReady(self.id));
                }
                return;
            }
            if let Some(b) = browser {
                if loading != 0 {
                    panel::loading(self.id);
                    emit(self.id, Event::NavigationStarted);
                } else {
                    shield::forget_blank(self.id);
                }
                emit(
                    self.id,
                    Event::LoadingChanged {
                        loading: loading != 0,
                        back: back != 0,
                        forward: forward != 0,
                    },
                );
                if loading == 0 {
                    emit(self.id, Event::SecurityChanged(security(self.id, b)));
                }
            }
        }
        fn on_load_start(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _transition: TransitionType,
        ) {
            if let Some(f) = frame.filter(|f| f.is_main() != 0 && !shield::opening(self.id)) {
                upgrade::committed(self.id);
                find::committed(self.id);
                sleep::committed(self.id);
            hang::committed(self.id);
                shield::committed(self.id, &CefString::from(&f.url()).to_string());
                panel::withdraw(self.id, None);
                ui::post(ui::Cmd::Shield);
            }
        }
        fn on_load_error(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            code: Errorcode,
            _text: Option<&CefString>,
            url: Option<&CefString>,
        ) {
            if let (Some(_), Some(f)) = (browser, frame)
                && f.is_main() != 0
            {
                let url = url.map(ToString::to_string).unwrap_or_default();
                let code = code.get_raw();
                if code != upgrade::ABORTED {
                    if !url.is_empty() {
                        emit(self.id, Event::AddressChanged(url.clone()));
                    }
                    emit(self.id, Event::LoadFailed(code));
                }
                if let Some((http, reason)) = upgrade::failed(self.id, &url, code) {
                    panel::offer(self.id, http, reason);
                } else if code == NO_NAME && shield::settings(|s| s.dns) == Dns::Required {
                    panel::tell(
                        self.id,
                        "There is no such name, or the secure DNS server does not answer. \
                         Unencrypted DNS was not used."
                            .into(),
                        None,
                    );
                }
            }
        }
    }
}

wrap_life_span_handler! {
    struct TabLife { id: TabId }
    impl LifeSpanHandler {
        #[allow(clippy::too_many_arguments)]
        fn on_before_popup(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _id: i32,
            url: Option<&CefString>,
            _name: Option<&CefString>,
            disposition: WindowOpenDisposition,
            gesture: i32,
            _features: Option<&PopupFeatures>,
            _window: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra: Option<&mut Option<DictionaryValue>>,
            _access: Option<&mut i32>,
        ) -> i32 {
            if gesture != 0 {
                open_tab(self.id, url, disposition);
            }
            1
        }
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            state(|s| s.live += 1);
            if let Some(browser) = browser {
                shield::attach(self.id, browser);
            }
        }
        fn do_close(&self, _browser: Option<&mut Browser>) -> i32 {
            // The default would close the window that all tabs share. Removing
            // this tab's view completes the close instead.
            // CEF would no longer report downloads of a closed tab.
            if sleep::is_leaving(self.id) {
                if downloads::running_in(self.id) > 0 {
                    sleep::stay(self.id, false);
                } else {
                    ui::post(ui::Cmd::Unloaded(self.id));
                }
            } else if downloads::running_in(self.id) > 0 && !state(|s| s.closing) {
                panel::tell(
                    self.id,
                    "A download of this tab is not finished. Closing cancels it.".into(),
                    Some(panel::Act::CancelAndClose),
                );
            } else {
                ui::post(ui::Cmd::Remove(self.id));
            }
            1
        }
        fn on_before_close(&self, _browser: Option<&mut Browser>) {
            if state(|s| {
                s.live = s.live.saturating_sub(1);
                s.live == 0 && s.opened && s.window.is_none()
            }) {
                quit_message_loop();
            }
        }
    }
}

wrap_request_handler! {
    struct Requests { id: TabId, private: bool }
    impl RequestHandler {
        fn on_render_process_terminated(
            &self,
            browser: Option<&mut Browser>,
            status: TerminationStatus,
            _code: i32,
            _text: Option<&CefString>,
        ) {
            let Some(b) = browser.filter(|_| !shield::opening(self.id)) else {
                return;
            };
            sleep::committed(self.id);
            hang::committed(self.id);
            emit(
                self.id,
                Event::LoadingChanged {
                    loading: false,
                    back: b.can_go_back() != 0,
                    forward: b.can_go_forward() != 0,
                },
            );
            let text = if status == TerminationStatus::PROCESS_OOM {
                "This page needed too much memory and was stopped."
            } else {
                "This page stopped working."
            };
            panel::tell(self.id, text.into(), Some(panel::Act::Reload));
        }
        fn on_open_urlfrom_tab(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            url: Option<&CefString>,
            disposition: WindowOpenDisposition,
            gesture: i32,
        ) -> i32 {
            if disposition == WindowOpenDisposition::CURRENT_TAB {
                return 0;
            }
            if gesture != 0 {
                open_tab(self.id, url, disposition);
            }
            1
        }
        fn on_before_browse(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            gesture: i32,
            _redirect: i32,
        ) -> i32 {
            if let (Some(f), Some(r)) = (frame, request)
                && f.is_main() != 0
            {
                // Typing a phrase on the certificate warning of Chromium adds an
                // exception and reloads, whatever the settings say. Without the
                // exception, that load fails like the first one.
                if let Some(context) =
                    browser.and_then(|b| b.host()).and_then(|h| h.request_context())
                {
                    context.clear_certificate_exceptions(None);
                }
                let url = CefString::from(&r.url()).to_string();
                if let Some(command) = start_command(&url) {
                    // No other page can ask for these.
                    let ours = state(|s| {
                        let tab = s.tabs.get(self.id);
                        tab.is_some_and(|t| s.start.contains(&t.page.address))
                    });
                    if gesture != 0 && ours {
                        ui::post(ui::Cmd::Button(command));
                    }
                    return 1;
                }
                if !state(|s| s.start.contains(&url)) && WebAddress::parse(&url).is_err() {
                    return i32::from(!(url == shield::BLANK && shield::opening(self.id)));
                }
            }
            0
        }
        fn resource_request_handler(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _request: Option<&mut Request>,
            _is_navigation: i32,
            _is_download: i32,
            request_initiator: Option<&CefString>,
            _disable_default_handling: Option<&mut i32>,
        ) -> Option<ResourceRequestHandler> {
            shield::resource_handler(Some(self.id), self.private, request_initiator)
        }
    }
}

/// Page-initiated tabs keep the opener's privacy context and get no opener
/// handle. Only validated web addresses are accepted.
fn open_tab(id: TabId, url: Option<&CefString>, disposition: WindowOpenDisposition) {
    if let Some(url) = url.and_then(|u| WebAddress::parse(&u.to_string()).ok()) {
        ui::post(ui::Cmd::Open {
            url,
            opener: id,
            activate: disposition != WindowOpenDisposition::NEW_BACKGROUND_TAB,
        });
    }
}

wrap_jsdialog_handler! {
    struct Dialogs { id: TabId }
    impl JsdialogHandler {
        fn on_before_unload_dialog(
            &self,
            _browser: Option<&mut Browser>,
            _message: Option<&CefString>,
            _is_reload: i32,
            callback: Option<&mut JsdialogCallback>,
        ) -> i32 {
            // Nobody asked to unload this page, so it stays without a question.
            if sleep::is_leaving(self.id) && let Some(callback) = callback {
                sleep::stay(self.id, true);
                callback.cont(0, None);
                return 1;
            }
            state(|s| s.prompted = s.closing);
            0
        }
    }
}

wrap_download_image_callback! {
    struct Icon { id: TabId, url: String }
    impl DownloadImageCallback {
        fn on_download_image_finished(
            &self,
            _url: Option<&CefString>,
            _status: i32,
            image: Option<&mut Image>,
        ) {
            let Some(image) = image.filter(|i| i.is_empty() == 0).cloned() else {
                return;
            };
            state(|s| {
                if let Some(tab) = s.tabs.get(self.id).filter(|t| t.page.favicon == self.url) {
                    let past = s.past_icons.entry(self.id).or_default();
                    past.retain(|(url, _)| *url != tab.page.address);
                    if past.len() == 20 {
                        past.remove(0);
                    }
                    past.push((tab.page.address.clone(), image.clone()));
                    s.icons.insert(self.id, image);
                }
            });
            ui::changed(self.id, false);
        }
    }
}
