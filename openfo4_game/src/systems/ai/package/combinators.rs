use crate::systems::ai::{Behavior, Context, Status};

#[derive(Debug)]
pub struct Stacked {
    children: Vec<Box<dyn Behavior>>,
    active: Option<usize>,
    status: Status,
}

impl Stacked {
    pub fn new(children: Vec<Box<dyn Behavior>>) -> Self {
        Self {
            children,
            active: None,
            status: Status::Success,
        }
    }
}

impl Behavior for Stacked {
    fn start(&mut self, ctx: &mut Context<'_>) {
        for (index, child) in self.children.iter_mut().enumerate() {
            if child.is_valid(ctx) {
                child.start(ctx);
                self.active = Some(index);
                break;
            }
        }
    }

    fn update(&mut self, ctx: &mut Context<'_>) -> Status {
        let Some(active) = self.active else {
            return self.status;
        };

        let status = self.children[active].update(ctx);
        if status != Status::Running {
            self.active = None;
            self.status = status;
        }

        status
    }

    fn finish(&mut self, ctx: &mut Context<'_>) {
        if let Some(active) = self.active {
            self.children[active].finish(ctx);
            self.active = None;
        }
    }
}

#[derive(Debug)]
pub struct Sequence {
    children: Vec<Box<dyn Behavior>>,
    current: Option<usize>,
    status: Status,
}

impl Sequence {
    pub fn new(children: Vec<Box<dyn Behavior>>) -> Self {
        Self {
            children,
            current: None,
            status: Status::Success,
        }
    }
}

impl Behavior for Sequence {
    fn start(&mut self, ctx: &mut Context<'_>) {
        if let Some(first) = self.children.first_mut() {
            first.start(ctx);
            self.current = Some(0);
        }
    }

    fn update(&mut self, ctx: &mut Context<'_>) -> Status {
        let Some(mut current) = self.current else {
            return self.status;
        };

        loop {
            let status = self.children[current].update(ctx);
            if status == Status::Running {
                return status;
            }

            self.children[current].finish(ctx);
            self.status = status;
            self.current = None;

            let Some(next) = self.children.get_mut(current + 1) else {
                return status;
            };

            next.start(ctx);
            self.current = Some(current + 1);
            current = current + 1;
        }
    }

    fn finish(&mut self, ctx: &mut Context<'_>) {
        if let Some(current) = self.current.take() {
            self.children[current].finish(ctx);
        }
    }
}

#[derive(Debug)]
pub struct Simultaneous {
    children: Vec<Box<dyn Behavior>>,
    status: Status,
    active: bool,
}

impl Simultaneous {
    pub fn new(children: Vec<Box<dyn Behavior>>) -> Self {
        Self {
            children,
            status: Status::Success,
            active: true,
        }
    }
}

impl Behavior for Simultaneous {
    fn start(&mut self, ctx: &mut Context<'_>) {
        for child in &mut self.children {
            child.start(ctx);
        }

        self.active = true;
    }

    fn update(&mut self, ctx: &mut Context<'_>) -> Status {
        if !self.active {
            return self.status;
        }

        for child in &mut self.children {
            let status = child.update(ctx);
            if status == Status::Running {
                continue;
            }

            self.status = status;
            self.active = false;

            for child in &mut self.children {
                child.finish(ctx);
            }

            return status;
        }

        Status::Running
    }

    fn finish(&mut self, ctx: &mut Context<'_>) {
        if !self.active {
            return;
        }

        for child in &mut self.children {
            child.finish(ctx);
        }

        self.active = false;
    }
}
