/// Page stack: folders push, back pops, never below the start page.
pub struct Navigator {
    stack: Vec<String>,
    /// A program's page is shown: where to return to, and that page.
    auto: Option<(Vec<String>, String)>,
}

impl Navigator {
    pub fn new(start: &str) -> Self {
        Navigator { stack: vec![start.to_string()], auto: None }
    }

    pub fn current(&self) -> &str {
        self.stack.last().expect("start page")
    }

    pub fn open(&mut self, page: &str) {
        self.stack.push(page.to_string());
    }

    /// A new profile: pages that are gone leave the stack; without the current page, back to the start.
    pub fn rebase(&mut self, start: &str, exists: impl Fn(&str) -> bool) {
        let current = self.current().to_string();
        let mut stack = vec![start.to_string()];
        if current != start && exists(&current) {
            stack.extend(self.stack.drain(1..).filter(|p| p != start && exists(p)));
            if stack.last() != Some(&current) {
                stack.push(current);
            }
        }
        self.stack = stack;
        self.auto = self.auto.take().filter(|(_, page)| exists(page)).map(|(mut home, page)| {
            // As for the stack: its first entry is the start page, which may be another one now.
            home.remove(0);
            home.retain(|p| p != start && exists(p));
            home.insert(0, start.to_string());
            (home, page)
        });
    }

    /// Another program is in front; `page` is the one its rule names. True: the current page changed.
    pub fn app(&mut self, page: Option<&str>) -> bool {
        let before = self.current().to_string();
        // Still in the app: its page or a folder opened from it. Else the user moved on, and that stays.
        let kept = self.auto.take().filter(|(_, p)| self.stack.contains(p));
        match page {
            Some(page) if kept.as_ref().is_some_and(|(_, p)| p == page) => self.auto = kept,
            Some(page) => {
                let home = kept.map_or_else(|| self.stack.clone(), |(home, _)| home);
                self.stack = vec![home[0].clone(), page.to_string()];
                self.auto = Some((home, page.to_string()));
            }
            None => {
                if let Some((home, _)) = kept {
                    self.stack = home;
                }
            }
        }
        self.current() != before
    }

    pub fn back(&mut self) {
        if self.stack.len() > 1 {
            self.stack.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Navigator;

    #[test]
    fn app_page_and_back_to_where_it_was() {
        let mut n = Navigator::new("s");
        n.open("a");
        assert!(n.app(Some("ps")));
        assert_eq!(n.current(), "ps");
        assert!(n.app(None));
        assert_eq!(n.current(), "a");
        n.back();
        assert_eq!(n.current(), "s");
    }

    #[test]
    fn back_on_the_app_page_leads_to_start_and_the_choice_stays() {
        let mut n = Navigator::new("s");
        n.open("a");
        n.app(Some("ps"));
        n.back();
        assert_eq!(n.current(), "s");
        assert!(!n.app(None));
        assert_eq!(n.current(), "s");
    }

    #[test]
    fn folder_of_the_app_page_still_returns() {
        let mut n = Navigator::new("s");
        n.app(Some("ps"));
        n.open("brushes");
        assert!(n.app(None));
        assert_eq!(n.current(), "s");
    }

    #[test]
    fn one_app_to_the_next_keeps_the_first_place() {
        let mut n = Navigator::new("s");
        n.open("a");
        n.app(Some("ps"));
        assert!(n.app(Some("pr")));
        n.app(None);
        assert_eq!(n.current(), "a");
    }

    #[test]
    fn a_short_look_elsewhere() {
        let mut n = Navigator::new("s");
        n.open("a");
        n.app(Some("ps"));
        n.app(None);
        n.app(Some("ps"));
        assert_eq!(n.current(), "ps");
        n.app(None);
        assert_eq!(n.current(), "a");
    }

    #[test]
    fn two_programs_one_page_keep_the_folder() {
        let mut n = Navigator::new("s");
        n.app(Some("adobe"));
        n.open("brushes");
        assert!(!n.app(Some("adobe")));
        assert_eq!(n.current(), "brushes");
    }

    #[test]
    fn deleted_app_page() {
        let mut n = Navigator::new("s");
        n.open("a");
        n.app(Some("ps"));
        n.rebase("s", |p| p != "ps");
        assert_eq!(n.current(), "s");
        assert!(!n.app(None));
    }

    #[test]
    fn new_start_page_while_in_an_app() {
        let mut n = Navigator::new("s");
        n.app(Some("ps"));
        n.rebase("t", |_| true);
        n.app(None);
        assert_eq!(n.current(), "t", "not the old start page above the new one");
    }

    #[test]
    fn deleted_return_page() {
        let mut n = Navigator::new("s");
        n.open("a");
        n.app(Some("ps"));
        n.rebase("s", |p| p != "a");
        n.app(None);
        assert_eq!(n.current(), "s");
    }
}
