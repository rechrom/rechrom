pub fn set_presentation_thread_priority() {
    unsafe extern "C" {
        fn setpriority(which: i32, who: u32, prio: i32) -> i32;
    }
    const PRIO_PROCESS: i32 = 0;
    const PRESENTATION_NICE_VALUE: i32 = -8;
    // `who == 0` names the calling thread: the nice value is per-thread
    // under NPTL. Lacking CAP_SYS_NICE is expected and left at default.
    let _ = unsafe { setpriority(PRIO_PROCESS, 0, PRESENTATION_NICE_VALUE) };
}
