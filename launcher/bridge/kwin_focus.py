"""One-shot KWin 6 focus via the VM's user bus; no packages or persistent rules.

libdbus is already part of Plasma. A private connection receives only our own
script's result, authenticated against KWin's bus owner. No journal scraping.
"""
import ctypes as C
from ctypes.util import find_library
import json
from pathlib import Path
import secrets
import tempfile
import time

SOURCE = Path(__file__).with_suffix('.js').read_text()
CALLBACK_PATH = b'/org/stillconsole/Focus'
CALLBACK_INTERFACE = b'org.stillconsole.Focus'


class FocusError(Exception):
    pass


class PrivateBus:
    def __init__(self):
        self.lib = C.CDLL(find_library('dbus-1') or 'libdbus-1.so.3')
        pointer, integer, string = C.c_void_p, C.c_int, C.c_char_p
        signatures = {
            'dbus_threads_init_default': (integer, []),
            'dbus_bus_get_private': (pointer, [integer, pointer]),
            'dbus_bus_get_unique_name': (string, [pointer]),
            'dbus_connection_set_exit_on_disconnect': (None, [pointer, integer]),
            'dbus_message_new_method_call': (pointer, [string, string, string, string]),
            'dbus_message_append_args': (integer, [pointer, integer]),
            'dbus_message_get_args': (integer, [pointer, pointer, integer]),
            'dbus_connection_send_with_reply_and_block': (pointer, [pointer, pointer, integer, pointer]),
            'dbus_message_is_method_call': (integer, [pointer, string, string]),
            'dbus_message_get_sender': (string, [pointer]),
            'dbus_message_get_path': (string, [pointer]),
            'dbus_connection_read_write': (integer, [pointer, integer]),
            'dbus_connection_pop_message': (pointer, [pointer]),
            'dbus_message_new_method_return': (pointer, [pointer]),
            'dbus_connection_send': (integer, [pointer, pointer, pointer]),
            'dbus_connection_flush': (None, [pointer]),
            'dbus_message_unref': (None, [pointer]),
            'dbus_connection_close': (None, [pointer]),
            'dbus_connection_unref': (None, [pointer]),
        }
        for name, (result, args) in signatures.items():
            function = getattr(self.lib, name)
            function.restype, function.argtypes = result, args
        if not self.lib.dbus_threads_init_default():
            raise FocusError('dbus_initialization_failed')
        self.connection = self.lib.dbus_bus_get_private(0, None)
        if not self.connection:
            raise FocusError('session_bus_unavailable')
        self.lib.dbus_connection_set_exit_on_disconnect(self.connection, 0)
        self.name = self.lib.dbus_bus_get_unique_name(self.connection).decode()

    def value(self, message, kind):
        value = C.c_char_p() if kind == 's' else C.c_int32()
        if not self.lib.dbus_message_get_args(message, None, ord(kind), C.byref(value), C.c_int(0)):
            raise FocusError('unexpected_dbus_reply')
        return value.value.decode() if kind == 's' else value.value

    def call(self, service, path, interface, method, args=(), result=None):
        message = self.lib.dbus_message_new_method_call(*(value.encode() for value in (service, path, interface, method)))
        if not message:
            raise FocusError('dbus_message_failed')
        try:
            for argument in args:
                value = C.c_char_p(argument.encode())
                if not self.lib.dbus_message_append_args(message, ord('s'), C.byref(value), C.c_int(0)):
                    raise FocusError('dbus_argument_failed')
            reply = self.lib.dbus_connection_send_with_reply_and_block(self.connection, message, 800, None)
            if not reply:
                raise FocusError('kwin_call_failed')
            try:
                return self.value(reply, result) if result else None
            finally:
                self.lib.dbus_message_unref(reply)
        finally:
            self.lib.dbus_message_unref(message)

    def receive(self, sender, timeout=.8):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            self.lib.dbus_connection_read_write(self.connection, 20)
            message = self.lib.dbus_connection_pop_message(self.connection)
            if not message:
                continue
            try:
                if (self.lib.dbus_message_get_sender(message) != sender.encode() or
                    self.lib.dbus_message_get_path(message) != CALLBACK_PATH or
                    not self.lib.dbus_message_is_method_call(message, CALLBACK_INTERFACE, b'Result')):
                    continue
                value = self.value(message, 's')
                reply = self.lib.dbus_message_new_method_return(message)
                if not reply:
                    raise FocusError('dbus_reply_failed')
                try:
                    self.lib.dbus_connection_send(self.connection, reply, None)
                    self.lib.dbus_connection_flush(self.connection)
                finally:
                    self.lib.dbus_message_unref(reply)
                return json.loads(value)
            finally:
                self.lib.dbus_message_unref(message)
        raise FocusError('kwin_result_timeout')

    def close(self):
        if self.connection:
            self.lib.dbus_connection_close(self.connection)
            self.lib.dbus_connection_unref(self.connection)
            self.connection = None


def run(request):
    bus = PrivateBus()
    label = 'stillconsole-focus-' + secrets.token_hex(12)
    loaded = False
    try:
        owner = bus.call('org.freedesktop.DBus', '/org/freedesktop/DBus', 'org.freedesktop.DBus', 'GetNameOwner', ('org.kde.KWin',), 's')
        # Pin every command to this exact KWin process, even if the WM restarts.
        with tempfile.TemporaryDirectory(prefix='stillconsole-kwin-') as directory:
            script = Path(directory) / 'focus.js'
            expression = SOURCE + '\ncallDBus(' + ','.join(json.dumps(value) for value in (
                bus.name, CALLBACK_PATH.decode(), CALLBACK_INTERFACE.decode(), 'Result')) + ',JSON.stringify(stillConsoleFocus(' + json.dumps(request) + ')));'
            script.write_text(expression)
            script.chmod(0o600)
            loaded = True
            script_id = bus.call(owner, '/Scripting', 'org.kde.kwin.Scripting', 'loadScript', (str(script), label), 'i')
            if script_id < 0:
                raise FocusError('kwin_script_rejected')
            try:
                bus.call(owner, f'/Scripting/Script{script_id}', 'org.kde.kwin.Script', 'run')
                result = bus.receive(owner)
            finally:
                bus.call(owner, '/Scripting', 'org.kde.kwin.Scripting', 'unloadScript', (label,))
                loaded = False
            return result
    finally:
        if loaded:
            try:
                bus.call(owner, '/Scripting', 'org.kde.kwin.Scripting', 'unloadScript', (label,))
            except FocusError:
                pass
        bus.close()


def capture():
    try:
        result = run({'op': 'capture'})
        if result.get('ok') is True:
            return ('kwin-dbus', result['target'])
        reason = result.get('reason', 'console_not_active')
    except (OSError, ValueError, KeyError, FocusError) as error:
        reason = str(error) if isinstance(error, FocusError) else 'kwin_unavailable'
    return ('kwin-dbus', {'capture_error': reason})


def restore(target, returning=False):
    if 'capture_error' in target:
        return {'attempted': False, 'restored': False, 'reason': target['capture_error']}
    try:
        return run({'op': 'return' if returning else 'restore', 'target': target})
    except (OSError, ValueError, FocusError) as error:
        return {'attempted': True, 'restored': False, 'reason': str(error) if isinstance(error, FocusError) else 'kwin_unavailable'}
