"""Compare a local WebSocket in Chromium and Rechrom. Needs aiohttp and Playwright."""

import asyncio
import json
import os
from pathlib import Path

from aiohttp import web, WSMsgType
from playwright.async_api import async_playwright

DEMO = Path(__file__).resolve().parents[3] / "examples/browser-in-browser"
PAGE = """<!doctype html><meta charset="utf-8"><script>
const log = [];
const ws = new WebSocket(location.origin.replace(/^http/, 'ws') + '/echo', ['sheet']);
ws.binaryType = 'arraybuffer';
ws.onopen = () => {
  log.push(['open', ws.protocol, ws.readyState]);
  ws.send('表格\\0🌐');
  ws.send(new Uint8Array([0, 255, 17]));
};
ws.onmessage = e => log.push(typeof e.data === 'string' ? e.data : Array.from(new Uint8Array(e.data)));
ws.onerror = () => log.push('error');
ws.onclose = e => {
  log.push(['close', e.code, e.reason, e.wasClean, ws.readyState]);
  fetch('/report', {method:'POST', body:JSON.stringify(log)});
};
</script>"""


async def check():
    reports = asyncio.Queue()
    handshakes = []

    async def index(request):
        return web.Response(text=PAGE, content_type="text/html")

    async def report(request):
        reports.put_nowait(json.loads(await request.text()))
        return web.Response(status=204)

    async def echo(request):
        handshakes.append(request.headers.get("Origin"))
        channel = web.WebSocketResponse(protocols=["sheet"])
        await channel.prepare(request)
        async for message in channel:
            if message.type == WSMsgType.TEXT:
                await channel.send_str(message.data)
            elif message.type == WSMsgType.BINARY:
                await channel.send_bytes(message.data)
                await channel.close(code=3001, message="结束".encode())
                break
        return channel

    app = web.Application()
    app.add_routes([web.get("/", index), web.get("/echo", echo), web.post("/report", report)])
    runner = web.AppRunner(app)
    await runner.setup()
    await web.TCPSite(runner, "127.0.0.1", 0).start()
    origin = f"http://127.0.0.1:{runner.addresses[0][1]}"
    try:
        async with async_playwright() as pw:
            browser = await pw.chromium.launch(executable_path=os.environ.get("CHROMIUM"))

            async def run(url):
                page = await browser.new_page()
                try:
                    await page.goto(url, wait_until="commit")
                    return await asyncio.wait_for(reports.get(), timeout=60)
                finally:
                    await page.close()

            async def guest(enabled):
                flags = ["--allow-socket", origin] if enabled else []
                server = await asyncio.create_subprocess_exec(
                    "node", "server.mjs", "--port", "0", "--url", origin + "/", *flags,
                    cwd=DEMO, stdout=asyncio.subprocess.PIPE,
                )
                try:
                    line = await asyncio.wait_for(server.stdout.readline(), 10)
                    assert line.startswith(b"Rechrom Web demo listening at "), line
                    return await run(line.decode().split()[-1])
                finally:
                    if server.returncode is None:
                        server.terminate()
                    await asyncio.wait_for(server.wait(), 10)

            expected = await run(origin)
            assert expected[0] == ["open", "sheet", 1] and expected[-1][1] == 3001, expected
            actual = await guest(True)
            print("WebSocket", actual)
            assert actual == expected, (actual, expected)
            denied = await guest(False)
            print("HTTP only", denied)
            assert denied == ["error", ["close", 1006, "", False, 3]], denied
            assert handshakes == [origin, origin], handshakes
            await browser.close()
    finally:
        await runner.cleanup()


if __name__ == "__main__":
    asyncio.run(check())
