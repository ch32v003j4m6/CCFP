//! Progress of flash reads and writes (`data/progress_watcher.cpp`).

/// Receives `(done, total)` in bytes.
pub type OnProgress = Box<dyn FnMut(usize, usize) + Send>;

#[derive(Default)]
pub struct ProgressWatcher {
    total_read: usize,
    total_write: usize,
    read_started: bool,
    write_started: bool,
    done_read: usize,
    done_write: usize,
    disabled: bool,
    on_read: Option<OnProgress>,
    on_write: Option<OnProgress>,
}

impl ProgressWatcher {
    pub fn do_on_read_progress(&mut self, f: OnProgress) {
        self.on_read = Some(f);
    }

    pub fn do_on_write_progress(&mut self, f: OnProgress) {
        self.on_write = Some(f);
    }

    pub fn enable(&mut self, enable: bool) {
        self.disabled = !enable;
    }

    fn emit_read(&mut self, done: usize, total: usize) {
        if let Some(f) = self.on_read.as_mut() {
            f(done, total);
        }
    }

    fn emit_write(&mut self, done: usize, total: usize) {
        if let Some(f) = self.on_write.as_mut() {
            f(done, total);
        }
    }

    pub fn read_progress(&mut self, chunk: usize) {
        if !self.disabled && self.read_started && chunk > 0 {
            self.done_read += chunk;
            self.emit_read(self.done_read, self.total_read);
        }
    }

    pub fn write_progress(&mut self, chunk: usize) {
        if !self.disabled && self.write_started && chunk > 0 {
            self.done_write += chunk;
            self.emit_write(self.done_write, self.total_write);
        }
    }

    pub fn read_start(&mut self, total: usize) {
        if self.disabled {
            return;
        }
        self.read_started = true;
        self.total_read = total;
        self.done_read = 0;
    }

    pub fn read_finish(&mut self) {
        if self.disabled {
            return;
        }
        self.read_started = false;
        if self.done_read != self.total_read {
            self.emit_read(self.total_read, self.total_read);
        }
    }

    pub fn write_start(&mut self, total: usize) {
        if self.disabled {
            return;
        }
        self.write_started = true;
        self.total_write = total;
        self.done_write = 0;
    }

    pub fn write_finish(&mut self) {
        if self.disabled {
            return;
        }
        self.write_started = false;
        if self.done_write != self.total_write {
            self.emit_write(self.total_write, self.total_write);
        }
    }
}
