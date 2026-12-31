use crate::{Destination, Page, WebAddress};
use std::ops::Range;

pub type TabId = i32;
pub type GroupId = u32;
pub const MAX_TABS: usize = 64;
pub const MAX_CLOSED: usize = 20;
pub const MAX_GROUP_NAME: usize = 40;
/// The names of the group colors. How they look depends on the theme.
pub const GROUP_COLORS: [&str; 6] = ["Blue", "Red", "Amber", "Green", "Purple", "Teal"];

/// A group is made of neighbors, and all of them are private or none is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub id: GroupId,
    pub name: String,
    /// An index into `GROUP_COLORS`.
    pub color: u8,
    pub collapsed: bool,
    private: bool,
}

/// What the tab strip shows, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Group(GroupId),
    Tab(TabId),
}

pub struct Tab {
    pub id: TabId,
    pub private: bool,
    /// Pinned tabs come first and belong to no group.
    pub pinned: bool,
    pub group: Option<GroupId>,
    pub destination: Destination,
    pub page: Page,
}

impl Tab {
    /// The restore target. A tab with no committed address yet has only its
    /// requested destination. Anything that is not a web page is the start page.
    pub fn current_destination(&self) -> Destination {
        if self.page.address.is_empty() {
            return self.destination.clone();
        }
        WebAddress::parse(&self.page.address)
            .map(Destination::Web)
            .unwrap_or(Destination::StartPage)
    }
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct RegularSession {
    pub destinations: Vec<Destination>,
    pub active: usize,
    pub closed: Vec<Destination>,
    /// This many tabs from the start are pinned.
    pub pinned: usize,
    pub groups: Vec<SavedGroup>,
}

/// A group of `count` tabs from the index `first`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedGroup {
    pub name: String,
    pub color: u8,
    pub collapsed: bool,
    pub first: usize,
    pub count: usize,
}

#[derive(Default)]
pub struct Tabs {
    pub items: Vec<Tab>,
    pub active: Option<TabId>,
    groups: Vec<Group>,
    next_group: GroupId,
    /// Two tabs that are shown side by side when one of them is active.
    split: Option<[TabId; 2]>,
    closed: Vec<Destination>,
    next_id: TabId,
}

impl Tabs {
    pub fn restore(snapshot: RegularSession) -> Self {
        let mut tabs = Self {
            closed: snapshot.closed,
            ..Default::default()
        };
        for dest in snapshot.destinations {
            tabs.create(dest, false);
        }
        for tab in tabs.items.iter_mut().take(snapshot.pinned) {
            tab.pinned = true;
        }
        for group in snapshot.groups {
            let id = tabs.add_group(group.name, group.color, false);
            tabs.groups[id as usize - 1].collapsed = group.collapsed;
            for tab in tabs.items.iter_mut().skip(group.first).take(group.count) {
                tab.group = Some(id);
            }
        }
        tabs.arrange();
        tabs.active = tabs.items.get(snapshot.active).map(|t| t.id);
        tabs
    }

    pub fn forget_closed(&mut self) {
        self.closed.clear();
    }

    pub fn get(&self, id: TabId) -> Option<&Tab> {
        self.items.iter().find(|t| t.id == id)
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.items.iter_mut().find(|t| t.id == id)
    }

    pub fn create(&mut self, destination: Destination, private: bool) -> Option<TabId> {
        if self.items.len() >= MAX_TABS {
            return None;
        }
        self.next_id = self.next_id.checked_add(1)?;
        let id = self.next_id;
        self.items.push(Tab {
            id,
            private,
            pinned: false,
            group: None,
            destination,
            page: Page::default(),
        });
        self.active = Some(id);
        Some(id)
    }

    pub fn switch(&mut self, id: TabId) {
        if self.get(id).is_some() {
            self.active = Some(id);
        }
    }

    pub fn cycle(&mut self, delta: isize) {
        if let Some(index) = self.items.iter().position(|t| Some(t.id) == self.active) {
            let next = (index as isize + delta).rem_euclid(self.items.len() as isize) as usize;
            self.active = Some(self.items[next].id);
        }
    }

    /// Place a tab opened from another one directly after it and into its group.
    pub fn move_after(&mut self, id: TabId, opener: TabId) {
        if id == opener || self.get(opener).is_none() {
            return;
        }
        if let Some(index) = self.items.iter().position(|t| t.id == id) {
            let mut tab = self.items.remove(index);
            let at = self.items.iter().position(|t| t.id == opener);
            if let Some(opener) = at.map(|i| &self.items[i])
                && opener.private == tab.private
            {
                tab.group = opener.group;
            }
            self.items.insert(at.map_or(index, |i| i + 1), tab);
            self.arrange();
        }
    }

    /// Move a tab by one place. A tab moves inside its group, and at the edge it
    /// takes the group along. Pinned and other tabs do not mix.
    pub fn reorder(&mut self, id: TabId, forward: bool) {
        let Some(index) = self.items.iter().position(|t| t.id == id) else {
            return;
        };
        let next = if forward {
            Some(index + 1)
        } else {
            index.checked_sub(1)
        };
        let Some(next) = next.filter(|n| *n < self.items.len()) else {
            return;
        };
        let (tab, other) = (&self.items[index], &self.items[next]);
        if tab.pinned != other.pinned {
            return;
        }
        if tab.group.is_some() && tab.group == other.group {
            return self.items.swap(index, next);
        }
        let (a, b) = (self.block(index), self.block(next));
        if forward {
            self.items[a.start..b.end].rotate_left(a.len());
        } else {
            self.items[b.start..a.end].rotate_left(b.len());
        }
    }

    /// The group around an index, or only the tab there.
    fn block(&self, index: usize) -> Range<usize> {
        let Some(group) = self.items[index].group else {
            return index..index + 1;
        };
        let first = self.items.iter().position(|t| t.group == Some(group));
        let count = self.count(group);
        let first = first.unwrap_or(index);
        first..first + count
    }

    /// Restore the order after any change: pinned tabs, then the others with
    /// each group together where its first tab is.
    fn arrange(&mut self) {
        let (pinned, others): (Vec<_>, Vec<_>) = std::mem::take(&mut self.items)
            .into_iter()
            .partition(|t| t.pinned);
        let mut order: Vec<GroupId> = Vec::new();
        let mut keyed: Vec<(usize, Tab)> = Vec::new();
        let mut keys = Vec::new();
        for (key, tab) in others.into_iter().enumerate() {
            let at = match tab.group {
                Some(group) => match order.iter().position(|g| *g == group) {
                    Some(known) => keys[known],
                    None => {
                        order.push(group);
                        keys.push(key);
                        key
                    }
                },
                None => key,
            };
            keyed.push((at, tab));
        }
        // A stable sort, so that tabs of a group keep their order.
        keyed.sort_by_key(|(at, _)| *at);
        self.items = pinned;
        self.items.extend(keyed.into_iter().map(|(_, tab)| tab));
        self.groups.retain(|g| order.contains(&g.id));
        if self
            .split
            .is_some_and(|pair| pair.iter().any(|id| self.get(*id).is_none()))
        {
            self.split = None;
        }
    }

    // ---- Pinned tabs and groups ----

    pub fn pin(&mut self, id: TabId, pinned: bool) {
        let Some(index) = self.items.iter().position(|t| t.id == id) else {
            return;
        };
        if self.items[index].pinned == pinned {
            return;
        }
        let mut tab = self.items.remove(index);
        tab.pinned = pinned;
        tab.group = None;
        // The end of the pinned tabs is also the start of the others.
        let at = self.items.iter().take_while(|t| t.pinned).count();
        self.items.insert(at, tab);
        self.arrange();
    }

    fn add_group(&mut self, name: String, color: u8, private: bool) -> GroupId {
        self.next_group += 1;
        self.groups.push(Group {
            id: self.next_group,
            name,
            color: color % GROUP_COLORS.len() as u8,
            collapsed: false,
            private,
        });
        self.next_group
    }

    /// Start a group with one tab. It takes a color that is not in use, if any.
    pub fn group(&mut self, id: TabId) -> Option<GroupId> {
        let private = self.get(id)?.private;
        let used = |c: &u8| self.groups.iter().any(|g| g.color == *c);
        let color = (0..GROUP_COLORS.len() as u8).find(|c| !used(c));
        let color = color.unwrap_or(self.next_group as u8 % GROUP_COLORS.len() as u8);
        self.leave(id);
        let group = self.add_group(String::new(), color, private);
        self.join(id, group);
        Some(group)
    }

    /// The groups that a tab could move to.
    pub fn groups_for(&self, id: TabId) -> Vec<Group> {
        let Some(tab) = self.get(id) else {
            return Vec::new();
        };
        let others = self.groups.iter();
        others
            .filter(|g| g.private == tab.private && Some(g.id) != tab.group)
            .cloned()
            .collect()
    }

    /// The tab becomes the last one of the group and is no longer pinned.
    pub fn join(&mut self, id: TabId, group: GroupId) {
        let Some(private) = self.get_group(group).map(|g| g.private) else {
            return;
        };
        let Some(index) = self.items.iter().position(|t| t.id == id) else {
            return;
        };
        if self.items[index].private != private || self.items[index].group == Some(group) {
            return;
        }
        let mut tab = self.items.remove(index);
        tab.pinned = false;
        tab.group = Some(group);
        let last = self.items.iter().rposition(|t| t.group == Some(group));
        self.items.insert(last.map_or(index, |i| i + 1), tab);
        self.arrange();
    }

    /// The tab moves directly behind its group.
    pub fn leave(&mut self, id: TabId) {
        let Some(index) = self.items.iter().position(|t| t.id == id) else {
            return;
        };
        let Some(group) = self.items[index].group else {
            return;
        };
        let mut tab = self.items.remove(index);
        tab.group = None;
        let last = self.items.iter().rposition(|t| t.group == Some(group));
        self.items.insert(last.map_or(index, |i| i + 1), tab);
        self.arrange();
    }

    /// The tabs of the group stay where they are.
    pub fn ungroup(&mut self, group: GroupId) {
        for tab in self.items.iter_mut().filter(|t| t.group == Some(group)) {
            tab.group = None;
        }
        self.arrange();
    }

    pub fn get_group(&self, id: GroupId) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }

    pub fn count(&self, group: GroupId) -> usize {
        let tabs = self.items.iter();
        tabs.filter(|t| t.group == Some(group)).count()
    }

    pub fn change_group(&mut self, id: GroupId, change: impl FnOnce(&mut Group)) {
        if let Some(group) = self.groups.iter_mut().find(|g| g.id == id) {
            change(group);
            group.name = crate::label(group.name.trim(), MAX_GROUP_NAME);
        }
    }

    /// Tabs of a collapsed group are hidden, except those on the screen.
    pub fn entries(&self) -> Vec<Entry> {
        let mut entries = Vec::new();
        let mut last = None;
        for tab in &self.items {
            let group = tab.group.and_then(|g| self.get_group(g));
            if let Some(group) = group
                && last != Some(group.id)
            {
                entries.push(Entry::Group(group.id));
            }
            last = tab.group;
            if !group.is_some_and(|g| g.collapsed) || self.shown().contains(&tab.id) {
                entries.push(Entry::Tab(tab.id));
            }
        }
        entries
    }

    // ---- Split screen ----

    /// The tabs on the screen, from left to right.
    pub fn shown(&self) -> Vec<TabId> {
        match (self.split, self.active) {
            (Some(pair), Some(active)) if pair.contains(&active) => pair.to_vec(),
            (_, active) => active.into_iter().collect(),
        }
    }

    /// Show another tab to the right of the active one.
    pub fn split_with(&mut self, other: TabId) {
        if let Some(active) = self.active
            && active != other
            && self.get(other).is_some()
        {
            self.split = Some([active, other]);
        }
    }

    pub fn end_split(&mut self) {
        self.split = None;
    }

    /// The tab next to the active one.
    pub fn partner(&self) -> Option<TabId> {
        self.shown().into_iter().find(|t| Some(*t) != self.active)
    }

    pub fn close(&mut self, id: TabId, remember: bool) {
        let Some(index) = self.items.iter().position(|t| t.id == id) else {
            return;
        };
        let tab = self.items.remove(index);
        if remember && !tab.private {
            self.closed.push(tab.current_destination());
            if self.closed.len() > MAX_CLOSED {
                self.closed.remove(0);
            }
        }
        if self.active == Some(id) {
            let other = self.split.filter(|pair| pair.contains(&id));
            let other = other.and_then(|pair| pair.into_iter().find(|t| *t != id));
            self.active = other.or(self
                .items
                .get(index.min(self.items.len().saturating_sub(1)))
                .map(|t| t.id));
        }
        self.arrange();
    }

    pub fn can_reopen(&self) -> bool {
        !self.closed.is_empty()
    }

    pub fn reopen(&mut self) -> Option<TabId> {
        if self.items.len() >= MAX_TABS {
            return None;
        }
        let dest = self.closed.last()?.clone();
        let id = self.create(dest, false)?;
        self.closed.pop();
        Some(id)
    }

    pub fn snapshot(&self) -> RegularSession {
        let regular: Vec<_> = self.items.iter().filter(|t| !t.private).collect();
        RegularSession {
            active: regular
                .iter()
                .position(|t| Some(t.id) == self.active)
                .unwrap_or(0),
            destinations: regular.iter().map(|t| t.current_destination()).collect(),
            closed: self.closed.clone(),
            pinned: regular.iter().filter(|t| t.pinned).count(),
            groups: self.saved_groups(&regular),
        }
    }

    fn saved_groups(&self, regular: &[&Tab]) -> Vec<SavedGroup> {
        let saved = |g: &Group| {
            Some(SavedGroup {
                name: g.name.clone(),
                color: g.color,
                collapsed: g.collapsed,
                first: regular.iter().position(|t| t.group == Some(g.id))?,
                count: self.count(g.id),
            })
        };
        let mut groups: Vec<_> = self.groups.iter().filter_map(saved).collect();
        groups.sort_by_key(|g| g.first);
        groups
    }
}

/// The part of a row of entries that fits into the space, around one of them.
pub fn fit(widths: &[i32], at: usize, space: i32) -> Range<usize> {
    if widths.is_empty() {
        return 0..0;
    }
    let at = at.min(widths.len() - 1);
    let (mut range, mut used) = (at..at + 1, widths[at]);
    loop {
        let before = range
            .start
            .checked_sub(1)
            .filter(|i| used + widths[*i] <= space);
        if let Some(i) = before {
            range.start = i;
            used += widths[i];
        }
        let after = Some(range.end).filter(|i| *i < widths.len() && used + widths[*i] <= space);
        if let Some(i) = after {
            range.end = i + 1;
            used += widths[i];
        }
        if before.is_none() && after.is_none() {
            return range;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Event;

    fn web(name: &str) -> Destination {
        Destination::Web(WebAddress::parse(&format!("https://{name}.example/")).unwrap())
    }

    #[test]
    fn tabs_are_independent_and_reorder_preserves_selection() {
        let mut tabs = Tabs::default();
        let a = tabs.create(web("a"), false).unwrap();
        let b = tabs.create(web("b"), false).unwrap();
        tabs.get_mut(a)
            .unwrap()
            .page
            .apply(Event::TitleChanged("A".into()));
        tabs.get_mut(b).unwrap().page.apply(Event::LoadingChanged {
            loading: true,
            back: true,
            forward: false,
        });
        let c = tabs.create(web("c"), false).unwrap();
        tabs.move_after(c, a);
        assert_eq!(
            tabs.items.iter().map(|t| t.id).collect::<Vec<_>>(),
            [a, c, b]
        );
        tabs.close(c, false);
        tabs.switch(b);
        tabs.reorder(b, false);
        assert_eq!(tabs.items[0].id, b);
        assert_eq!(tabs.active, Some(b));
        tabs.cycle(1);
        assert_eq!(tabs.active, Some(a));
        assert_eq!(tabs.get(a).unwrap().page.title, "A");
        assert!(!tabs.get(a).unwrap().page.loading);
        assert!(tabs.get(b).unwrap().page.can_go_back);
        tabs.close(a, true);
        assert_eq!(tabs.active, Some(b));
        let restored = tabs.reopen().unwrap();
        assert_eq!(tabs.get(restored).unwrap().destination, web("a"));
    }

    #[test]
    fn private_tabs_never_enter_snapshots_or_closed_tabs() {
        let mut tabs = Tabs::default();
        let a = tabs.create(web("regular"), false).unwrap();
        let p = tabs.create(web("secret"), true).unwrap();
        tabs.get_mut(a)
            .unwrap()
            .page
            .apply(Event::AddressChanged("https://redirect.example/".into()));
        assert_eq!(tabs.snapshot().destinations, vec![web("redirect")]);
        tabs.get_mut(a)
            .unwrap()
            .page
            .apply(Event::AddressChanged("data:text/html,start".into()));
        assert_eq!(tabs.snapshot().destinations, vec![Destination::StartPage]);
        tabs.get_mut(a)
            .unwrap()
            .page
            .apply(Event::AddressChanged("https://redirect.example/".into()));
        tabs.close(p, true);
        assert!(tabs.reopen().is_none());
        tabs.close(a, true);
        let snapshot = tabs.snapshot();
        assert!(snapshot.destinations.is_empty());
        assert_eq!(snapshot.closed, vec![web("redirect")]);
        let mut restored = Tabs::restore(snapshot);
        assert!(restored.reopen().is_some());
    }

    #[test]
    fn capacity_does_not_consume_recently_closed_tab() {
        let mut tabs = Tabs::default();
        let first = tabs.create(web("saved"), false).unwrap();
        tabs.close(first, true);
        for _ in 0..MAX_TABS {
            tabs.create(Destination::StartPage, false).unwrap();
        }
        assert!(tabs.reopen().is_none());
        tabs.close(tabs.active.unwrap(), false);
        let reopened = tabs.reopen().unwrap();
        assert_eq!(tabs.get(reopened).unwrap().destination, web("saved"));
    }

    fn regular(names: &[&str]) -> (Tabs, Vec<TabId>) {
        let mut tabs = Tabs::default();
        let ids = names.iter().map(|n| tabs.create(web(n), false).unwrap());
        let ids = ids.collect();
        (tabs, ids)
    }

    fn order(tabs: &Tabs) -> Vec<TabId> {
        tabs.items.iter().map(|t| t.id).collect()
    }

    #[test]
    fn pinned_tabs_stay_first_and_groups_together() {
        let (mut tabs, ids) = regular(&["a", "b", "c", "d", "e"]);
        let [a, b, c, d, e] = ids[..] else { panic!() };
        tabs.pin(c, true);
        assert_eq!(order(&tabs), [c, a, b, d, e]);
        // Neither side of the pinned tabs can be crossed.
        tabs.reorder(c, true);
        tabs.reorder(a, false);
        assert_eq!(order(&tabs), [c, a, b, d, e]);

        let group = tabs.group(a).unwrap();
        tabs.join(d, group);
        assert_eq!(order(&tabs), [c, a, d, b, e]);
        tabs.reorder(a, true);
        assert_eq!(order(&tabs), [c, d, a, b, e]);
        // At its edge a tab moves the group, and others jump over it.
        tabs.reorder(a, true);
        assert_eq!(order(&tabs), [c, b, d, a, e]);
        tabs.reorder(e, false);
        assert_eq!(order(&tabs), [c, b, e, d, a]);

        // A page opened from a grouped tab joins it, from a pinned one does not.
        let f = tabs.create(web("f"), false).unwrap();
        tabs.move_after(f, d);
        let g = tabs.create(web("g"), false).unwrap();
        tabs.move_after(g, c);
        assert_eq!(order(&tabs), [c, g, b, e, d, f, a]);
        assert_eq!(tabs.get(f).unwrap().group, Some(group));

        tabs.leave(d);
        assert_eq!(order(&tabs), [c, g, b, e, f, a, d]);
        // Pinning takes a tab out of its group, and an empty group is gone.
        tabs.pin(a, true);
        tabs.close(f, false);
        assert!(tabs.get_group(group).is_none());
        assert_eq!(order(&tabs), [c, a, g, b, e, d]);
        tabs.pin(c, false);
        assert_eq!(order(&tabs), [a, c, g, b, e, d]);
    }

    #[test]
    fn a_collapsed_group_shows_only_tabs_on_the_screen() {
        let (mut tabs, ids) = regular(&["a", "b", "c", "d"]);
        let group = tabs.group(ids[1]).unwrap();
        tabs.join(ids[2], group);
        tabs.change_group(group, |g| g.collapsed = true);
        let head = Entry::Group(group);
        let tab = |i: usize| Entry::Tab(ids[i]);
        assert_eq!(tabs.entries(), [tab(0), head, tab(3)]);
        tabs.switch(ids[2]);
        assert_eq!(tabs.entries(), [tab(0), head, tab(2), tab(3)]);
        tabs.split_with(ids[1]);
        assert_eq!(tabs.entries(), [tab(0), head, tab(1), tab(2), tab(3)]);
    }

    #[test]
    fn a_split_lasts_until_one_of_its_tabs_closes() {
        let (mut tabs, ids) = regular(&["a", "b", "c"]);
        tabs.split_with(ids[2]);
        assert_eq!(tabs.shown(), [ids[2]]);
        tabs.split_with(ids[0]);
        assert_eq!(tabs.shown(), [ids[2], ids[0]]);
        tabs.switch(ids[1]);
        assert_eq!((tabs.shown(), tabs.partner()), (vec![ids[1]], None));
        tabs.switch(ids[0]);
        assert_eq!(tabs.shown(), [ids[2], ids[0]]);
        tabs.close(ids[0], false);
        assert_eq!((tabs.active, tabs.shown()), (Some(ids[2]), vec![ids[2]]));
    }

    #[test]
    fn snapshots_keep_the_layout_of_regular_tabs_only() {
        let mut tabs = Tabs::default();
        let hidden = tabs.create(web("hidden"), true).unwrap();
        let a = tabs.create(web("a"), false).unwrap();
        let b = tabs.create(web("b"), false).unwrap();
        let c = tabs.create(web("c"), false).unwrap();
        let secret = tabs.group(hidden).unwrap();
        tabs.change_group(secret, |g| g.name = "Secret".into());
        let work = tabs.group(b).unwrap();
        tabs.change_group(work, |g| {
            g.name = "Work\n".into();
            g.collapsed = true;
        });
        tabs.join(c, work);
        // Private and regular tabs never share a group.
        tabs.join(a, secret);
        tabs.join(hidden, work);
        assert_eq!((tabs.count(secret), tabs.count(work)), (1, 2));
        assert_eq!(tabs.groups_for(a).len(), 1);
        tabs.pin(a, true);
        let snapshot = tabs.snapshot();
        assert_eq!(snapshot.pinned, 1);
        let group = SavedGroup {
            name: "Work".into(),
            color: 1,
            collapsed: true,
            first: 1,
            count: 2,
        };
        assert_eq!(snapshot.groups, [group]);
        assert_eq!(Tabs::restore(snapshot.clone()).snapshot(), snapshot);
    }

    #[test]
    fn a_narrow_strip_keeps_the_selected_entry() {
        assert_eq!(fit(&[40, 100, 100, 100], 3, 400), 0..4);
        assert_eq!(fit(&[100; 6], 2, 350), 1..4);
        assert_eq!(fit(&[100; 6], 5, 250), 4..6);
        assert_eq!(fit(&[100; 3], 1, 10), 1..2);
        assert_eq!(fit(&[], 0, 10), 0..0);
    }
}
