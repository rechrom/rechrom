"""Verify that a real WASM trap in the Web example retains its cause and stack."""

import argparse
import os

from playwright.sync_api import sync_playwright


# (module (func (export "_initialize") unreachable))
TRAP = bytes.fromhex(
    "0061736d01000000 010401600000 03020100 "
    "070f010b5f696e697469616c697a650000 0a05010300000b"
)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("url")
    parser.add_argument("--engine", choices=["chromium", "webkit"], default="chromium")
    args = parser.parse_args()
    with sync_playwright() as pw:
        browser = getattr(pw, args.engine).launch(executable_path=os.getenv(args.engine.upper()))
        try:
            page = browser.new_page()
            page.route("**/rechrom.wasm", lambda r: r.fulfill(content_type="application/wasm", body=TRAP))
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
            assert "Worker UI, start" in message and "64 MiB" in message, failure
            assert "\n" not in message and "\n" in failure["stack"], failure
            assert page.locator("output").text_content() == message
            print(args.engine, message)
        finally:
            browser.close()


if __name__ == "__main__":
    main()
