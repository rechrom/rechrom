//! Benchmark implementations receive the resident owner as a per-call borrow.
//! The controller never stores a host handle or copies an owner facade.
// C2: moves with MicroBenchmarkControllerImpl (facade cc/benchmarks); its
// second impl is the facade BenchmarkContext.
pub trait HostHandle {
    fn IsNull(&self) -> bool;
}

impl HostHandle for compositor_tree::LayerTreeHostId {
    fn IsNull(&self) -> bool {
        self.0 == 0
    }
}
