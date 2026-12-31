"""Verify that a real WASM trap in the Web example retains its cause and stack."""

import argparse
import os

from playwright.sync_api import sync_playwright


# (module (func (export "_initialize") unreachable))
TRAP = bytes.fromhex(
    "0061736d01000000 010401600000 03020100 "
    "070f010b5f696e697469616c697a650000 0a05010300000b"
)


# start calls wasi.thread-spawn. The child writes the supplied diagnostic
# in two fd_write calls (24 + 40 bytes), then executes unreachable.
# The UI may receive a frame before the child runs. Export the empty
# _initialize function as frame too so the test observes the child's trap.
THREAD_TRAP = bytes.fromhex(
    "0061736d01000000011a0560017f017f60047f7f7f7f017f6000006000017f60027f7f00"
    "02480303656e76066d656d6f727902030180800104776173690c7468726561642d737061"
    "776e000016776173695f736e617073686f745f70726576696577310866645f7772697465"
    "000103050402000304073b050b5f696e697469616c697a65000205696e70757400030573"
    "74617274000411776173695f7468726561645f73746172740005056672616d650002"
    "0a2c0402000b05004180"
    "200b0600410010000b1a0041024100410141d00010011a410241084101410010011a000b"
    "0b5b020041000b10100000001800000028000000280000000041100b40"
)


def thread_trap(stderr):
    assert len(stderr) <= 64
    return THREAD_TRAP + stderr.ljust(64, b" ")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("url")
    parser.add_argument("--engine", choices=["chromium", "webkit"], default="chromium")
    args = parser.parse_args()
    with sync_playwright() as pw:
        browser = getattr(pw, args.engine).launch(executable_path=os.getenv(args.engine.upper()))
        try:
            panic = b"thread 'page' (5) panicked at /tmp/secret/test.rs:42:3:\nprivate\n"
            allocation = b"memory allocation of 4096 bytes failed\n"
            for module, worker, diagnostic in [
                (TRAP, "Worker UI, start", "wasm=0"),
                (thread_trap(panic), "Worker 2, wasi_thread_start", "page panic at test.rs:42:3"),
                (thread_trap(allocation), "Worker 2, wasi_thread_start", "memory allocation of 4096 bytes failed"),
            ]:
                page = browser.new_page()
                page.route("**/rechrom.wasm", lambda r: r.fulfill(content_type="application/wasm", body=module))
                page.add_init_script("""
                    const log = console.error;
                    console.error = err => {
                      if (err instanceof Error) window.failure = {message: err.message, stack: err.stack};
                      log(err);
                    };
                """)
                page.goto(args.url)
                page.wait_for_function("window.failure")
                failure = page.evaluate("window.failure")
                message = failure["message"]
                assert "RuntimeError" in message and "unreachable" in message.lower(), failure
                assert worker in message and "64 MiB" in message, failure
                assert diagnostic in message and ("wasm=0" if module == TRAP else "wasm=5") in message, failure
                assert "secret" not in message and "private" not in message, failure
                assert "\n" not in message and "\n" in failure["stack"], failure
                assert page.locator("output").text_content() == message
                print(args.engine, message)
                page.close()
        finally:
            browser.close()


if __name__ == "__main__":
    main()
