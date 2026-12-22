import base64
import hashlib
import io
import json
import unittest
from contextlib import redirect_stdout
from urllib.parse import urlsplit
from unittest.mock import patch, call
import temporary_cdp_probe as cdp
import vm_live_catalog as live

NONCE = b'0123456789abcdef'
ACCEPT = base64.b64encode(hashlib.sha1(base64.b64encode(NONCE) + b'258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest())
VALID = b'HTTP/1.1 101 Switching Protocols\r\nUpgrade: WebSocket\r\nConnection: keep-alive, Upgrade\r\nSec-WebSocket-Accept: ' + ACCEPT + b'\r\n\r\n'


class Socket:
    def __init__(self, response): self.response=response; self.sent=b''
    def __enter__(self): return self
    def __exit__(self, *_): pass
    def sendall(self, value): self.sent+=value
    def recv(self, size):
        value,self.response=self.response[:size],self.response[size:]
        return value


class ConnectionTests(unittest.TestCase):
    def handshake(self, response=VALID, url='ws://localhost:8080/devtools/page/fixture?mode=1'):
        socket=Socket(response)
        with patch.object(cdp.os,'urandom',return_value=NONCE):
            cdp.websocket_handshake(socket,urlsplit(url))
        return socket

    def test_exact_advertised_host_and_query_with_valid_upgrade(self):
        socket=self.handshake()
        self.assertIn(b'GET /devtools/page/fixture?mode=1 HTTP/1.1',socket.sent)
        self.assertIn(b'Host: localhost:8080',socket.sent)
        self.assertNotIn(b'Origin:',socket.sent)

    def test_rejection_reports_status_and_reason_without_secrets(self):
        body=b'Rejected WebSocket Origin; private-session=never-log-this'
        response=b'HTTP/1.1 403 Forbidden\r\nContent-Length: '+str(len(body)).encode()+b'\r\nSet-Cookie: never-log-cookie\r\n\r\n'+body
        with self.assertRaises(cdp.CDPHandshakeError) as caught: self.handshake(response)
        self.assertEqual((caught.exception.status,caught.exception.reason),(403,'origin_rejected'))
        self.assertFalse(caught.exception.retryable)
        self.assertNotIn('never-log',str(caught.exception))

    def test_accept_must_be_the_exact_unique_header_not_an_unrelated_header(self):
        for response,reason in [
            (VALID.replace(b'Sec-WebSocket-Accept:',b'Unrelated:'),'invalid_websocket_accept'),
            (VALID.replace(ACCEPT,b'invalid'),'invalid_websocket_accept'),
            (VALID[:-2]+b'Sec-WebSocket-Accept: '+ACCEPT+b'\r\n\r\n','invalid_websocket_accept'),
            (VALID.replace(b'Upgrade: WebSocket',b'Upgrade: other'),'invalid_upgrade_header'),
            (VALID.replace(b'keep-alive, Upgrade',b'keep-alive'),'invalid_connection_header'),
        ]:
            with self.subTest(reason=reason), self.assertRaises(cdp.CDPHandshakeError) as caught: self.handshake(response)
            self.assertEqual(caught.exception.reason,reason)

    def test_external_targets_credentials_and_injection_are_rejected_before_connection(self):
        with patch.object(cdp.socket,'create_connection') as connect:
            for url in ['ws://example.org:8080/devtools/page/x','ws://127.0.0.1:8081/devtools/page/x',
                        'ws://name:password@127.0.0.1:8080/devtools/page/x','ws://@127.0.0.1:8080/devtools/page/x',
                        'ws://127.0.0.1:8080/devtools/page/x\r\nInjected: value','http://127.0.0.1:8080/devtools/page/x']:
                with self.subTest(url=url),self.assertRaises(cdp.Blocked): cdp.evaluate(url,'1')
            connect.assert_not_called()

    def test_ipv6_remains_loopback_and_connects_to_the_advertised_family(self):
        payload=json.dumps({'id':1,'result':{'result':{'value':42}}}).encode()
        socket=Socket(VALID+bytes([0x81,len(payload)])+payload)
        with patch.object(cdp.os,'urandom',return_value=NONCE),patch.object(cdp.socket,'create_connection',return_value=socket) as connect:
            self.assertEqual(cdp.evaluate('ws://[::1]:8080/devtools/page/fixture','42'),42)
        connect.assert_called_once_with(('::1',8080),timeout=6)
        self.assertIn(b'Host: [::1]:8080',socket.sent)

    def test_stale_target_is_refreshed_from_discovery_but_403_is_fatal(self):
        def discovery(name):
            return io.BytesIO(json.dumps([{'title':'SharedJSContext','webSocketDebuggerUrl':f'ws://127.0.0.1:8080/devtools/page/{name}'}]).encode())
        with patch.object(cdp,'bindings',return_value=['127.0.0.1:8080']), \
             patch.object(cdp.HTTP,'open',side_effect=[discovery('old'),discovery('new')]), \
             patch.object(cdp,'evaluate',side_effect=[cdp.CDPHandshakeError(404,'target_unavailable'),{'initialized':True}]) as evaluate,redirect_stdout(io.StringIO()):
            self.assertEqual(live.read_catalog(),(None,None))
            self.assertTrue(live.read_catalog()[1]['initialized'])
            self.assertTrue(evaluate.call_args_list[1].args[0].endswith('/new'))
        with patch.object(cdp,'bindings',return_value=['127.0.0.1:8080']), \
             patch.object(cdp.HTTP,'open',return_value=discovery('blocked')), \
             patch.object(cdp,'evaluate',side_effect=cdp.CDPHandshakeError(403,'origin_rejected')),redirect_stdout(io.StringIO()):
            with self.assertRaises(cdp.CDPHandshakeError): live.read_catalog()

    def test_handshake_failure_still_disables_cdp_in_finally(self):
        with patch.object(cdp.Path,'read_text',return_value='ID=bazzite'),patch.object(cdp.Path,'exists',return_value=False), \
             patch.object(cdp,'command',return_value=type('Result',(),{'stdout':'kvm'})()), \
             patch.object(cdp.shutil,'which',side_effect=lambda name:'/usr/bin/'+name), \
             patch.object(cdp,'bindings',return_value=[]),patch.object(cdp,'client_pids',return_value=[123]), \
             patch.object(cdp,'stop_client') as stop,patch.object(cdp,'launch') as launch, \
             patch.object(cdp.signal,'signal'),patch.object(cdp.signal,'alarm'),patch.object(cdp.time,'sleep'),redirect_stdout(io.StringIO()):
            with self.assertRaises(cdp.CDPHandshakeError):
                with cdp.temporary_session(10): raise cdp.CDPHandshakeError(403,'origin_rejected')
            self.assertEqual(stop.call_args_list,[call(),call(force=True)])
            self.assertEqual(launch.call_args_list[-1],call([]))
            self.assertEqual(launch.call_args_list[0],call(['-cef-enable-debugging','-devtools-address','127.0.0.1','-devtools-port','8080']))

    def test_diagnostics_are_deduplicated(self):
        with patch.object(cdp,'_last_handshake_failure',None),redirect_stdout(io.StringIO()) as output:
            for _ in range(3): cdp.report_handshake(cdp.CDPHandshakeError(404,'target_unavailable'))
            self.assertEqual(len(output.getvalue().splitlines()),1)
