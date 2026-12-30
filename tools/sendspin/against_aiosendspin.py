#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Music Assistant's side of Sendspin, played by its own library (aiosendspin 14.0.0) in strict mode,
against examples/log-player. Run it through against-aiosendspin.sh.

The server's clock is an hour ahead of the player's and 100 ppm fast, and here both are known: so the
time the player gives to each block can be compared with the right one.

The idea of driving a player with the reference library, strict, is that of tests/fake_ma_sendspin.py of
hassmic (MIT, Julian Imhof); no code is taken from it.
"""
import asyncio
import base64
import json
import logging
import os
import secrets
import socket
import sys
import time

import numpy as np
from aiosendspin.models.types import MediaCommand, PairMethod
from aiosendspin.noise import Identity, InMemoryServerPairingStore
from aiosendspin.noise.keys import psk_id_for
from aiosendspin.noise.pairing import PairingAttempt
from aiosendspin.noise.trust_store import ServerPairingRecord
from aiosendspin.server import AudioFormat, ClientAddedEvent, SendspinServer
from aiosendspin.server.roles.metadata.state import Metadata

RATE = 48000
AHEAD_US = 3_600_000_000
FAST = 1 + 100e-6
MONO = AudioFormat(sample_rate=RATE, bit_depth=16, channels=1)

failed = []


def check(ok, what):
    print(("ok    " if ok else "FAIL  ") + what, flush=True)
    if not ok:
        failed.append(what)


class Clock:
    """The machine's raw clock, an hour ahead and a little fast."""

    def now_us(self):
        return int(time.clock_gettime_ns(time.CLOCK_MONOTONIC_RAW) / 1000 * FAST) + AHEAD_US

    @staticmethod
    def here(server_us):
        return (server_us - AHEAD_US) / FAST


async def until(condition, seconds=10.0):
    end = time.monotonic() + seconds
    while not (r := condition()) and time.monotonic() < end:
        await asyncio.sleep(0.02)
    return r


class Warnings(logging.Handler):
    """What the library complains of."""

    def __init__(self):
        super().__init__(logging.WARNING)
        self.lines = []

    def emit(self, record):
        self.lines.append(record.getMessage())

    def take(self):
        lines, self.lines = self.lines, []
        return lines


class Reasons(logging.Handler):
    """The reasons of client/goodbye the library writes in its journal: a connection turned away at the
    door is not kept anywhere else."""

    def __init__(self):
        super().__init__(logging.DEBUG)
        self.reasons = ""
        logger = logging.getLogger("aiosendspin.server.connection")
        logger.setLevel(logging.DEBUG)
        logger.addHandler(self)

    def emit(self, record):
        if "client/goodbye" in record.msg:
            self.reasons += record.getMessage().lower()


class Player:
    """log-player and what it said."""

    def __init__(self, program, folder, name):
        self.program = program
        self.state = os.path.join(folder, name + ".json")
        self.pcm = os.path.join(folder, name + ".pcm")
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            self.port = s.getsockname()[1]
        self.url = f"ws://127.0.0.1:{self.port}/sendspin"
        self.events = []

    async def start(self):
        self.process = await asyncio.create_subprocess_exec(
            self.program, str(self.port), self.state, self.pcm,
            stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE)
        self.reader = asyncio.create_task(self.read())
        self.id = (await self.said("ready"))["id"]

    async def read(self):
        while line := await self.process.stdout.readline():
            self.events.append(json.loads(line))

    def all(self, event, since=0):
        return [e for e in self.events[since:] if e["event"] == event]

    async def said(self, event, since=0, seconds=10.0, **fields):
        """The first event like this, or None."""
        def found():
            return next((e for e in self.all(event, since)
                         if all(e[k] == v for k, v in fields.items())), None)
        return await until(found, seconds)

    def tell(self, line):
        self.process.stdin.write(line.encode() + b"\n")

    async def kill(self):
        if self.process.returncode is None:
            self.process.kill()
        await self.process.wait()
        await self.reader

    def read_state(self):
        with open(self.state) as f:
            return json.load(f)

    def write_state(self, change):
        state = self.read_state()
        change(state)
        with open(self.state, "w") as f:
            json.dump(state, f)


def sine(start, frames):
    n = np.arange(start, start + frames)
    return (8000 * np.sin(2 * np.pi * 440 * n / RATE)).astype("<i2").tobytes()


def told(connection):
    """The reason of the player's client/goodbye, if it said one."""
    reason = connection.goodbye_reason
    return reason and reason.value


class Server:
    """The library, without its listener: it is that which announces itself, and it is not needed to
    call a player."""

    def __init__(self, name, player):
        self.player = player
        self.identity = Identity.generate()
        self.store = InMemoryServerPairingStore()
        self.name = name
        self.make()

    def make(self):
        self.lib = SendspinServer(
            asyncio.get_running_loop(), self.identity, self.name, pairing_store=self.store,
            allow_unencrypted=False, allow_noncompliant_clients=False, clock=Clock())

    @property
    def client(self):
        return self.lib.get_client(self.player.id)

    def role(self, name):
        return self.client.role(name) if self.client else None

    @property
    def connection(self):
        return self.client.connection

    async def call(self):
        self.lib.connect_to_client(self.player.url, retry_initial_connection=True)

    async def connected(self, seconds=20.0):
        return await until(lambda: self.client is not None and self.client.is_connected, seconds)

    async def ready(self):
        """Every role active and the player's state here."""
        return await until(lambda: self.role("player@v1") and self.role("player@v1").min_buffer_ms == 300)


def check_blocks(player, since, sent, what, first_us=None):
    """The blocks: whole, in a row, at the right time on our clock, before it."""
    blocks = player.all("audio", since)
    if not blocks:
        check(False, f"{what}: no audio")
        return
    total = sum(b["bytes"] for b in blocks)
    with open(player.pcm, "rb") as f:
        f.seek(-total, os.SEEK_END)
        got = f.read()
    check(got == sent, f"{what}: {total} bytes in {len(blocks)} blocks, the same that were sent ({len(sent)})")
    holes = [b["server_us"] - (a["server_us"] + a["bytes"] / 2 * 1e6 / RATE) for a, b in zip(blocks, blocks[1:])]
    worst = max(map(abs, holes), default=0)
    check(worst <= 2, f"{what}: the times follow each other (worst {worst:.1f} us)")
    if first_us is not None:
        check(abs(blocks[0]["server_us"] - first_us) <= 1, f"{what}: the first is at the time the server says")
    off = [b["local_us"] - Clock.here(b["server_us"]) for b in blocks]
    check(max(map(abs, off)) < 1000,
          f"{what}: the clock found is the right one (from {min(off):.0f} to {max(off):.0f} us)")
    early = min(b["local_us"] - b["now"] for b in blocks)
    check(early > 0, f"{what}: none is late (at least {early / 1000:.0f} ms ahead)")


async def play(server, stream, seconds, start=0):
    """Sends a sine, a tenth of a second at a time and at most one second ahead."""
    first, sent = None, b""
    for i in range(int(seconds * 10)):
        pcm = sine(start + i * 4800, 4800)
        stream.prepare_audio(pcm, MONO)
        at = await stream.commit_audio()
        first = at if first is None else first
        sent += pcm
        await stream.sleep_to_limit_buffer(1_000_000)
    return first, sent


async def opening(server, player):
    await server.call()
    check(await server.connected(), "the opening: Noise and both hellos, in strict mode")
    client = server.client
    check(client.info.name == "Log player" and client.client_id == player.id,
          f"client/hello: {client.info.name!r}, {client.info.supported_roles}")
    check(str(client.connection_security.psk_category) == "sentinel", "not paired: the published key")
    check(await player.said("admitted", paired=False), "the player let it in")
    check(server.role("player@v1") is None, "no role before the operator approves the player")
    await server.lib.approve_unpaired(player.id)
    check(await server.ready(), "server/activate: the roles are there and client/state came")
    role = server.role("player@v1")
    check((role.volume, role.muted, role.required_lead_time_ms, role.output_delay_ms) == (40, False, 300, 0),
          f"client/state: volume {role.volume}, muted {role.muted}, lead {role.required_lead_time_ms} ms")


async def streaming(server, player):
    group = server.client.group
    since = len(player.events)
    first, sent = await play(server, group.start_stream(), 4)
    check(await player.said("consent", since), "the first playback asked for a yes")
    started = await player.said("start", since)
    check(started and (started["channels"], started["rate"]) == (1, RATE), "stream/start: PCM, mono, 48 kHz")
    check(await player.said("group", since, playing=True), "group/update: playing")
    await until(lambda: sum(b["bytes"] for b in player.all("audio", since)) >= len(sent), 3)
    check_blocks(player, since, sent, "a note", first)

    role = server.role("player@v1")
    since = len(player.events)
    role.set_volume(30)
    check(await player.said("volume", since, volume=30), "volume from the server")
    check(await until(lambda: role.volume == 30), "…and back in client/state")
    role.set_mute(True)
    check(await player.said("mute", since, mute=True) and await until(lambda: role.muted), "mute from the server")
    role.set_mute(False)
    await until(lambda: not role.muted)
    player.tell("volume 55")
    check(await until(lambda: role.volume == 55), "volume from the player")
    role.set_output_delay(120)
    check(await player.said("delay", since, ms=120) and await until(lambda: role.output_delay_ms == 120),
          "the output delay, taken and told back")
    role.set_output_delay(0)
    await until(lambda: role.output_delay_ms == 0)


async def titles(server, player):
    group = server.client.group
    heard = []
    group.add_event_listener(lambda _g, e: heard.append(type(e).__name__))
    metadata, controller = group.group_role("metadata"), group.group_role("controller")
    since = len(player.events)
    metadata.set_metadata(Metadata(title="Títle one", artist="Artist", album="Album", track_progress=1000,
                                   track_duration=200_000, playback_speed=1000))
    check(await player.said("track", since, title="Títle one", artist="Artist", album="Album"), "a title")
    at = server.lib.clock.now_us() + 1_500_000
    metadata.set_metadata(Metadata(title="Two"), timestamp_us=at)
    two = await player.said("track", since, title="Two")
    late = two["now"] - Clock.here(at) if two else 1e9
    check(-1000 < late < 20_000, f"a title of the future, at its time ({late / 1000:.1f} ms after)")
    controller.set_supported_commands([MediaCommand.PLAY, MediaCommand.PAUSE, MediaCommand.NEXT])
    check(await player.said("controls", since, play=True, pause=True, next=True, previous=False), "the controls")
    player.tell("next")
    player.tell("pause")
    check(await until(lambda: {"ControllerNextEvent", "ControllerPauseEvent"} <= set(heard)),
          f"next and pause from the player: {sorted(set(heard))}")


async def clearing(server, player):
    group = server.client.group
    since = len(player.events)
    stream = group.start_stream()
    await play(server, stream, 1.5)
    # A track changed by hand: what is queued goes, the stream stays.
    before = len(player.events)
    stream = group.start_stream()
    first, sent = await play(server, stream, 1)
    cleared = await player.said("clear", before)
    check(cleared and cleared["from"] is None, "stream/clear")
    check(not player.all("end", since), "…without a stream/end")
    await until(lambda: player.events and sum(
        b["bytes"] for b in player.all("audio", player.events.index(cleared))) >= len(sent), 3)
    check_blocks(player, player.events.index(cleared), sent, "after the clear", first)
    await group.stop()
    check(await player.said("end", before), "stream/end")
    check(await player.said("group", before, playing=False), "group/update: stopped")

    # The body gives the loudspeaker to another music.
    since = len(player.events)
    await play(server, group.start_stream(), 1)
    player.tell("leave")
    check(await player.said("end", since), "client/leave: the player is silent at once")
    check(await until(lambda: server.client.group is not group or not server.client.group.has_active_stream),
          "…and the server takes it out of the music")
    await server.client.group.stop()


async def new_keys(server, player):
    """The library changes the keys of a connection only to pair. Our token pairing is not there yet, so the
    attempt ends in pair/abort, under the new keys, and everything has to go on."""
    group = server.client.group
    since = len(player.events)
    stream = group.start_stream()
    await play(server, stream, 1)
    connection = server.client.connection
    token = base64.urlsafe_b64decode(player.read_state()["pairing_psk"] + "=")
    attempt = PairingAttempt(method=PairMethod.PAIRING_PSK, pairing_psk=token, client_id=player.id)
    try:
        await asyncio.wait_for(server.lib.initiate_pairing(player.id, attempt), 15)
        check(False, "a pairing that is not there yet should not succeed")
    except Exception as e:  # noqa: BLE001: whatever it is, it is printed
        check("method_not_supported" in str(e) + repr(e), f"new keys, then pair/abort: {e!r}")
    security = server.client.connection_security
    check(server.client.connection is connection and str(security.psk_category) == "pairing",
          f"the same connection, on the token's key ({security.psk_category})")
    before = len(player.events)
    first, sent = await play(server, stream, 1)
    await until(lambda: sum(b["bytes"] for b in player.all("audio", before)) >= len(sent), 3)
    blocks = player.all("audio", since)
    check(player.all("audio", before) and not player.all("closed", since), "the music goes on under the new keys")
    holes = [b["server_us"] - (a["server_us"] + a["bytes"] / 2 * 1e6 / RATE) for a, b in zip(blocks, blocks[1:])]
    check(max(map(abs, holes)) <= 2 or player.all("clear", since), "…without a hole that was not told")
    role = server.role("player@v1")
    role.set_volume(21)
    check(await until(lambda: role.volume == 21), "…and so do the commands")
    await group.stop()


async def falling(server, player):
    # The player goes off as it should.
    await server.client.group.stop()
    connection = server.connection
    player.process.stdin.close()
    await player.process.wait()
    check(await until(lambda: told(connection) == "shutdown"), "the player goes off, and says so")
    await player.start()
    check(await server.connected(30), "…it comes back, and the server calls it again")
    await server.ready()

    # The player dies and comes back as itself.
    await player.kill()
    check(await until(lambda: not server.client.is_connected), "the player falls: the server sees it")
    await player.start()
    check(await server.connected(30), "…it comes back, and the server calls it again")
    await server.ready()
    since = len(player.events)
    first, sent = await play(server, server.client.group.start_stream(), 1)
    await until(lambda: sum(b["bytes"] for b in player.all("audio", since)) >= len(sent), 3)
    check_blocks(player, since, sent, "after the fall", first)
    check(not player.all("consent", since), "…with the yes it had")

    # The wire breaks in the middle of the music.
    since = len(player.events)
    server.client.connection.websocket_connection._response.connection.transport.abort()  # noqa: SLF001
    check(await player.said("end", since) and await player.said("closed", since), "the wire breaks: the music ends")
    # It would call again by itself, but after so many falls in a row it waits half a minute.
    await server.call()
    check(await player.said("admitted", since), "…and the server is let in again")

    # The server restarts with its own identity.
    await server.lib.close()
    check(await player.said("closed", since, why="Peer"), "the server goes")
    server.make()
    since = len(player.events)
    await server.call()
    check(await player.said("admitted", since) and await server.ready(), "…and is back")


async def second_server(server, player):
    other = Server("Other", player)
    await other.lib.approve_unpaired(player.id)
    since = len(player.events)
    others = Reasons()
    await other.call()
    goodbye = await player.said("closed", since)
    check(goodbye and goodbye["why"] == "Session(Goodbye(ConcurrentAttempt))", "a second server, idle, waits")
    check(await until(lambda: "concurrent_attempt" in others.reasons), "…and is told why")
    check(server.client.is_connected, "…and the first stays")
    await other.lib.close()


async def paired(server, player):
    """A pairing as one that was made: the same key on both sides."""
    await server.lib.close()
    await player.kill()
    psk = secrets.token_bytes(32)
    text = base64.urlsafe_b64encode(psk).decode().rstrip("=")
    record = {"server_id": server.lib.id, "psk": text}
    player.write_state(lambda s: s["records"].append(record))
    await server.store.store_record(ServerPairingRecord(psk_id_for(psk), psk, player.id, [PairMethod.PAIRING_PSK]))
    await player.start()
    server.make()
    since = len(player.events)
    await server.call()
    check(await player.said("admitted", since, paired=True), "a pairing: the long-term key")
    check(await server.ready() and server.client.is_paired, "…on both sides")
    since = len(player.events)
    first, sent = await play(server, server.client.group.start_stream(), 1)
    await until(lambda: sum(b["bytes"] for b in player.all("audio", since)) >= len(sent), 3)
    check_blocks(player, since, sent, "paired", first)
    await server.client.group.stop()

    # An attempt to pair again moves the session off its record and back: two changes of keys.
    token = base64.urlsafe_b64decode(player.read_state()["pairing_psk"] + "=")
    attempt = PairingAttempt(method=PairMethod.PAIRING_PSK, pairing_psk=token, client_id=player.id)
    since = len(player.events)
    try:
        await asyncio.wait_for(server.lib.initiate_pairing(player.id, attempt), 15)
    except Exception as e:  # noqa: BLE001
        print(f"      (the attempt: {e!r})")
    check(server.client.is_connected and str(server.client.connection_security.psk_category) == "long_term"
          and not player.all("closed", since), "to the token's key and back to the pairing, on one connection")

    await server.lib.unpair(player.id)
    check(await player.said("unpaired", since) and not player.read_state()["records"], "server/unpair")


async def lost(server, player):
    """The server has a pairing the player lost."""
    psk = secrets.token_bytes(32)
    await server.lib.close()
    await server.store.store_record(ServerPairingRecord(psk_id_for(psk), psk, player.id, [PairMethod.PAIRING_PSK]))
    server.make()
    since = len(player.events)
    await server.call()
    check(await player.said("admitted", since, paired=False, lost_pairing=True),
          "a pairing the player lost: the published key in its place")
    check(await server.connected(), "…and the server stays")


async def main():
    program, folder = sys.argv[1:]
    warnings = Warnings()
    logging.getLogger().addHandler(warnings)
    if level := os.environ.get("LOG"):
        everything = logging.StreamHandler()
        everything.setFormatter(logging.Formatter("%(relativeCreated)d %(name)s %(message)s"))
        logging.getLogger().addHandler(everything)
        logging.getLogger("aiosendspin").setLevel(level)
    player = Player(program, folder, "player")
    await player.start()
    server = Server("Music Assistant", player)
    for part in (opening, streaming, titles, clearing, new_keys, falling, second_server, paired, lost):
        print(f"--- {part.__name__}", flush=True)
        try:
            await asyncio.wait_for(part(server, player), 90)
        except Exception as e:  # noqa: BLE001: the next parts are still of interest
            check(False, f"{part.__name__}: {e!r}")
            if os.environ.get("TRACE"):
                logging.exception("trace")
        for line in warnings.take():
            print("      the library: " + line[:200])
            if "compliant" in line:
                check(False, "the library found a deviation")
    await server.lib.close()
    await player.kill()
    print(f"{len(failed)} failed" if failed else "all good")
    return 1 if failed else 0


sys.exit(asyncio.run(main()))
