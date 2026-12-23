use std::io;

pub fn set_presentation_thread_priority() {
    unsafe extern "C" {
        fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
    }
    const QOS_CLASS_USER_INTERACTIVE: u32 = 0x21;
    // Call only on workers that deliver or consume the presentation
    // deadline. This changes scheduling class, never realtime policy.
    let result = unsafe { pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0) };
    if result != 0 {
        eprintln!(
            "page-thread-priority: {}",
            io::Error::from_raw_os_error(result)
        );
    }
}
