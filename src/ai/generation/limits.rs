use crate::storage::Store;
use anyhow::{Result, ensure};
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

struct State {
    id: String,
    requests: usize,
    recovered: bool,
    started: Instant,
}

#[derive(Debug)]
pub(crate) struct ExecutionLimit(pub &'static str);

impl std::fmt::Display for ExecutionLimit {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.0)
    }
}

impl std::error::Error for ExecutionLimit {}

thread_local! {
    static ACTIVE: RefCell<Option<(PathBuf, Rc<RefCell<State>>)>> = const { RefCell::new(None) };
}

pub(crate) struct ExecutionScope {
    state: Rc<RefCell<State>>,
    previous: Option<(PathBuf, Rc<RefCell<State>>)>,
    installed: bool,
}

impl ExecutionScope {
    pub(crate) fn enter(store: &Store) -> Self {
        ACTIVE.with(|active| {
            let mut active = active.borrow_mut();
            if let Some((_, state)) = active.as_ref().filter(|(path, _)| *path == store.path) {
                return Self {
                    state: Rc::clone(state),
                    previous: None,
                    installed: false,
                };
            }
            let state = Rc::new(RefCell::new(State {
                id: uuid::Uuid::new_v4().to_string(),
                requests: 0,
                recovered: false,
                started: Instant::now(),
            }));
            let previous = active.replace((store.path.clone(), Rc::clone(&state)));
            Self {
                state,
                previous,
                installed: true,
            }
        })
    }

    pub(crate) fn reserve(&self) -> Result<()> {
        let mut state = self.state.borrow_mut();
        ensure!(
            state.started.elapsed() < Duration::from_secs(600),
            ExecutionLimit("本次任务耗时已达上限")
        );
        ensure!(
            state.requests < 64,
            ExecutionLimit("本次任务模型调用次数已达上限（包含整理、子调用与恢复）")
        );
        state.requests += 1;
        Ok(())
    }

    pub(crate) fn id(&self) -> String {
        self.state.borrow().id.clone()
    }

    pub(crate) fn recover(&self) -> Result<()> {
        let mut state = self.state.borrow_mut();
        ensure!(
            !state.recovered,
            ExecutionLimit("本次任务已使用上下文恢复机会")
        );
        state.recovered = true;
        Ok(())
    }
}

impl Drop for ExecutionScope {
    fn drop(&mut self) {
        if self.installed {
            ACTIVE.with(|active| *active.borrow_mut() = self.previous.take());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_scopes_share_attempts_and_recovery_but_new_execution_resets() {
        let path =
            std::env::temp_dir().join(format!("execution-limits-{}.db", uuid::Uuid::new_v4()));
        let store = Store::open(&path).unwrap();
        {
            let outer = ExecutionScope::enter(&store);
            outer.reserve().unwrap();
            {
                let inner = ExecutionScope::enter(&store);
                inner.recover().unwrap();
                for _ in 1..64 {
                    inner.reserve().unwrap();
                }
            }
            assert!(outer.reserve().is_err());
            assert!(outer.recover().is_err());
        }
        let next = ExecutionScope::enter(&store);
        next.reserve().unwrap();
        next.recover().unwrap();
        drop(next);
        drop(store);
        let _ = std::fs::remove_file(path);
    }
}
