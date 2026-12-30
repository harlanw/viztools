use super::Operation;
use crate::effects::Api;

pub(super) fn classify(api: &Api) -> Option<Operation> {
    use Operation::*;
    let krate = api.krate.as_str();
    let module = api.module.as_ref().map(|m| m.as_str()).unwrap_or_default();
    let owner = api.owner.as_str();
    let name = api.name.as_str();
    match (krate, module) {
        ("std" | "crossbeam_utils" | "crossbeam", "thread") => {
            thread(owner, name).then_some(Thread)
        }
        ("rayon" | "rayon_core", _) => parallel(owner, name).then_some(Thread),
        ("core" | "std", "task") if owner == "Waker" && matches!(name, "wake" | "wake_by_ref") => {
            Some(Task)
        }
        ("std" | "core", "sync")
            if api.atomic_access().is_some() || matches!(name, "fence" | "compiler_fence") =>
        {
            Some(Synchronize)
        }
        ("tokio", "task" | "runtime" | "")
        | ("tokio_util", "task")
        | ("async_std", "task")
        | (
            "smol" | "async_global_executor" | "async_executor" | "async_task" | "futures_executor",
            _,
        )
        | (
            "futures" | "futures_util" | "futures_task",
            "task" | "executor" | "spawn" | "spawn_ext",
        ) => executor(owner, name).then_some(Task),
        ("tokio", "time") => matches!(
            (owner, name),
            (
                "",
                "sleep" | "sleep_until" | "timeout" | "timeout_at" | "interval" | "interval_at"
            ) | ("Interval", "tick")
        )
        .then_some(Task),
        ("futures" | "futures_util", "stream") => matches!(
            (owner, name),
            (
                "StreamExt",
                "buffered" | "buffer_unordered" | "for_each_concurrent"
            ) | (
                "TryStreamExt",
                "try_buffered" | "try_buffer_unordered" | "try_for_each_concurrent"
            ) | (
                "FuturesUnordered" | "FuturesOrdered",
                "push" | "push_back" | "push_front"
            )
        )
        .then_some(Task),
        ("std" | "core" | "tokio" | "tokio_util" | "async_std", "sync")
        | ("async_std", "channel")
        | ("futures" | "futures_util", "lock" | "channel")
        | ("crossbeam_utils", "sync")
        | ("crossbeam", "sync" | "channel")
        | (
            "lock_api" | "parking_lot" | "async_lock" | "async_channel" | "crossbeam_channel"
            | "futures_channel" | "flume" | "oneshot" | "futures_locks",
            _,
        ) => (synchronization(owner, name) || channel(owner, name)).then_some(Synchronize),
        _ => None,
    }
}

fn thread(owner: &str, name: &str) -> bool {
    matches!(
        (owner, name),
        (
            "",
            "spawn" | "scope" | "park" | "park_timeout" | "sleep" | "sleep_until" | "yield_now"
        ) | (
            "Builder" | "ScopedThreadBuilder" | "Scope",
            "spawn" | "spawn_scoped" | "spawn_unchecked"
        ) | ("JoinHandle" | "ScopedJoinHandle", "join")
            | ("Thread", "unpark")
    )
}

fn parallel(owner: &str, name: &str) -> bool {
    matches!(
        (owner, name),
        (
            "" | "ThreadPool",
            "scope"
                | "scope_fifo"
                | "in_place_scope"
                | "in_place_scope_fifo"
                | "join"
                | "join_context"
                | "install"
                | "broadcast"
        ) | (
            "" | "Scope" | "ScopeFifo" | "ThreadPool",
            "spawn" | "spawn_fifo" | "spawn_broadcast"
        ) | (
            "ThreadPoolBuilder",
            "build" | "build_global" | "build_scoped"
        ) | ("IntoParallelIterator", "into_par_iter")
            | ("IntoParallelRefIterator", "par_iter")
            | ("IntoParallelRefMutIterator", "par_iter_mut")
            | ("ParallelBridge", "par_bridge")
            | (
                "ParallelSlice",
                "par_chunks" | "par_chunks_exact" | "par_windows" | "par_split"
            )
            | (
                "ParallelSliceMut",
                "par_chunks_mut"
                    | "par_chunks_exact_mut"
                    | "par_split_mut"
                    | "par_sort"
                    | "par_sort_by"
                    | "par_sort_by_key"
                    | "par_sort_unstable"
                    | "par_sort_unstable_by"
                    | "par_sort_unstable_by_key"
            )
    )
}

fn executor(owner: &str, name: &str) -> bool {
    matches!(
        (owner, name),
        (
            "Runtime" | "LocalRuntime" | "ThreadPool",
            "new" | "shutdown_timeout" | "shutdown_background"
        ) | (
            "Builder" | "ThreadPoolBuilder",
            "build" | "build_local" | "create"
        ) | ("Runtime" | "Handle" | "LocalSet", "enter")
            | (
                "JoinHandle" | "AbortHandle" | "Task",
                "abort" | "cancel" | "detach"
            )
            | (
                "JoinSet",
                "join_next"
                    | "join_next_with_id"
                    | "try_join_next"
                    | "try_join_next_with_id"
                    | "join_all"
                    | "abort_all"
                    | "detach_all"
                    | "shutdown"
            )
            | ("TaskTracker", "wait" | "close" | "reopen")
            | (
                "LocalSet" | "LocalPool" | "Executor" | "LocalExecutor",
                "run" | "run_until" | "run_until_stalled" | "tick" | "try_tick"
            )
            | (
                "" | "Runtime" | "Handle" | "LocalRuntime" | "LocalSet" | "BlockingPool",
                "block_on" | "block_in_place" | "yield_now" | "unblock"
            )
            | (
                "" | "Runtime"
                    | "Handle"
                    | "LocalRuntime"
                    | "LocalSet"
                    | "Builder"
                    | "JoinSet"
                    | "TaskTracker"
                    | "Executor"
                    | "LocalExecutor"
                    | "ThreadPool"
                    | "SpawnExt"
                    | "LocalSpawnExt",
                "spawn"
                    | "spawn_on"
                    | "spawn_local"
                    | "spawn_local_on"
                    | "spawn_blocking"
                    | "spawn_blocking_on"
                    | "spawn_with_handle"
                    | "spawn_local_with_handle"
                    | "spawn_ok"
                    | "spawn_local_ok"
            )
    )
}

fn synchronization(owner: &str, name: &str) -> bool {
    matches!(
        (owner, name),
        (
            "Mutex" | "ReentrantMutex",
            "lock"
                | "lock_owned"
                | "try_lock"
                | "try_lock_owned"
                | "blocking_lock"
                | "blocking_lock_owned"
                | "try_lock_for"
                | "try_lock_until"
                | "lock_arc"
        ) | (
            "RwLock",
            "read"
                | "write"
                | "try_read"
                | "try_write"
                | "read_owned"
                | "write_owned"
                | "try_read_owned"
                | "try_write_owned"
                | "blocking_read"
                | "blocking_write"
                | "upgradable_read"
                | "try_upgradable_read"
                | "try_read_for"
                | "try_write_for"
                | "try_read_until"
                | "try_write_until"
        ) | (
            "Condvar",
            "wait"
                | "wait_while"
                | "wait_timeout"
                | "wait_timeout_while"
                | "wait_for"
                | "wait_until"
                | "notify_one"
                | "notify_all"
        ) | ("Barrier" | "WaitGroup", "wait")
            | (
                "Once" | "OnceLock" | "OnceCell",
                "call_once"
                    | "call_once_force"
                    | "wait"
                    | "get_or_init"
                    | "get_or_try_init"
                    | "set"
            )
            | (
                "Semaphore",
                "acquire"
                    | "try_acquire"
                    | "acquire_owned"
                    | "try_acquire_owned"
                    | "acquire_many"
                    | "try_acquire_many"
                    | "acquire_many_owned"
                    | "try_acquire_many_owned"
                    | "add_permits"
                    | "close"
            )
            | (
                "Notify",
                "notified" | "notified_owned" | "notify_one" | "notify_last" | "notify_waiters"
            )
            | (
                "CancellationToken",
                "cancel" | "cancelled" | "cancelled_owned" | "run_until_cancelled"
            )
            | (
                "Parker" | "Unparker",
                "park" | "park_timeout" | "park_deadline" | "unpark"
            )
    )
}

fn channel(owner: &str, name: &str) -> bool {
    matches!(
        (owner, name),
        (
            "",
            "channel" | "sync_channel" | "unbounded_channel" | "bounded" | "unbounded"
        ) | (
            "Sender" | "SyncSender" | "UnboundedSender" | "Permit" | "OwnedPermit",
            "send"
                | "try_send"
                | "blocking_send"
                | "send_timeout"
                | "send_deadline"
                | "send_async"
                | "unbounded_send"
                | "send_replace"
                | "send_modify"
                | "send_if_modified"
                | "subscribe"
                | "reserve"
                | "reserve_owned"
                | "try_reserve"
                | "try_reserve_owned"
                | "reserve_many"
                | "closed"
                | "close"
                | "close_channel"
        ) | (
            "Receiver" | "UnboundedReceiver",
            "recv"
                | "try_recv"
                | "blocking_recv"
                | "recv_async"
                | "recv_many"
                | "blocking_recv_many"
                | "recv_timeout"
                | "recv_deadline"
                | "changed"
                | "wait_for"
                | "resubscribe"
                | "close"
        )
    )
}
