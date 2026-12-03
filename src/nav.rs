/// Page stack: folders push, back pops, never below the start page.
pub struct Navigator {
    stack: Vec<String>,
}

impl Navigator {
    pub fn new(start: &str) -> Self {
        Navigator { stack: vec![start.to_string()] }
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
    }

    pub fn back(&mut self) {
        if self.stack.len() > 1 {
            self.stack.pop();
        }
    }
}
