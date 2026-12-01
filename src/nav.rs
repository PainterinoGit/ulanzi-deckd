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

    pub fn back(&mut self) {
        if self.stack.len() > 1 {
            self.stack.pop();
        }
    }
}
