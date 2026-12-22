import os
from pathlib import Path
import threading
import unittest
from unittest.mock import patch
import kwin_focus as focus
import vm_install_bridge as bridge


class KWinTransportTests(unittest.TestCase):
    def test_one_shot_script_is_unloaded_and_temp_file_removed(self):
        class FakeBus:
            name = ':1.private'
            def __init__(self): self.calls=[]; self.script=None; self.closed=False
            def call(self, service, path, interface, method, args=(), result=None):
                self.calls.append((service,path,method,args))
                if method=='GetNameOwner': return ':1.kwin'
                if method=='loadScript':
                    self.script=Path(args[0]); self.assertions(self.script.read_text()); return 3
            def assertions(self, text):
                assert 'callDBus(":1.private"' in text
                assert 'keepAbove =' not in text
            def receive(self, sender):
                assert sender==':1.kwin'
                return {'ok':True,'target':{'id':'own','pid':42,'app':'firefox'}}
            def close(self): self.closed=True
        bus=FakeBus()
        with patch.object(focus,'PrivateBus',return_value=bus):
            result=focus.run({'op':'capture'})
        self.assertTrue(result['ok'])
        self.assertTrue(bus.closed)
        self.assertFalse(bus.script.exists())
        self.assertEqual([call[2] for call in bus.calls],['GetNameOwner','loadScript','run','unloadScript'])
        self.assertEqual(bus.calls[2][1],'/Scripting/Script3')

    def test_failure_still_unloads_only_our_script(self):
        with patch.object(focus,'PrivateBus') as factory:
            bus=factory.return_value
            bus.name=':1.private'
            bus.call.side_effect=[':1.kwin',3,None,None]
            bus.receive.side_effect=focus.FocusError('test_timeout')
            with self.assertRaises(focus.FocusError): focus.run({'op':'capture'})
            self.assertEqual(bus.call.call_args.args[3],'unloadScript')
            self.assertTrue(bus.call.call_args.args[4][0].startswith('stillconsole-focus-'))
            bus.close.assert_called_once()

    def test_vm_kde_wayland_uses_dbus_without_x11_tools(self):
        with patch.dict(os.environ,{'XDG_SESSION_TYPE':'wayland','XDG_CURRENT_DESKTOP':'KDE'}), \
             patch.object(bridge.cdp,'STEAM','/vm/steam'), \
             patch.object(focus,'capture',return_value=('kwin-dbus',{'id':'own'})) as capture, \
             patch.object(bridge.shutil,'which') as which:
            self.assertEqual(bridge.capture_console_window()[0],'kwin-dbus')
            capture.assert_called_once(); which.assert_not_called()

    def test_capture_failure_is_reported_without_activating_any_window(self):
        with patch.object(focus,'run',side_effect=focus.FocusError('kwin_call_failed')):
            _,target=focus.capture()
        with patch.object(focus,'run') as activate:
            self.assertEqual(focus.restore(target)['reason'],'kwin_call_failed')
            activate.assert_not_called()


@unittest.skipUnless(os.environ.get('STILLCONSOLE_ISOLATED_DBUS_TEST')=='1','requires an isolated dbus-run-session')
class PrivateBusTests(unittest.TestCase):
    def test_real_native_marshalling_and_private_callback_on_isolated_bus(self):
        first,second=focus.PrivateBus(),focus.PrivateBus()
        received=[]; errors=[]
        try:
            self.assertEqual(first.call('org.freedesktop.DBus','/org/freedesktop/DBus','org.freedesktop.DBus','GetNameOwner',('org.freedesktop.DBus',),'s'),'org.freedesktop.DBus')
            def send():
                try: second.call(first.name,focus.CALLBACK_PATH.decode(),focus.CALLBACK_INTERFACE.decode(),'Result',('{"ok":true}',)); received.append(True)
                except Exception as error: errors.append(error)
            thread=threading.Thread(target=send)
            thread.start()
            self.assertTrue(first.receive(second.name)['ok'])
            thread.join(timeout=2)
            self.assertFalse(thread.is_alive())
            self.assertFalse(errors)
            self.assertEqual(received,[True])
        finally:
            first.close();second.close()
