"""Loopback-only HTTPS fixture for the authenticated Kubo client test."""
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
import ssl
import subprocess
import sys
from urllib.parse import urlsplit


def openssl(*args):
    subprocess.run(["openssl", *args], check=True, stdout=subprocess.DEVNULL,
                   stderr=subprocess.PIPE)


Path("test.cnf").write_text("""
[req]
distinguished_name = subject
[subject]
[ca]
basicConstraints = critical,CA:TRUE
keyUsage = critical,keyCertSign
[server]
basicConstraints = critical,CA:FALSE
subjectAltName = IP:127.0.0.1
extendedKeyUsage = serverAuth
""")
openssl("req", "-config", "test.cnf", "-newkey", "rsa:2048", "-nodes", "-x509",
        "-subj", "/CN=Archivist test CA", "-keyout", "ca.key", "-out", "ca.pem",
        "-days", "1", "-extensions", "ca")
openssl("req", "-config", "test.cnf", "-newkey", "rsa:2048", "-nodes",
        "-subj", "/CN=localhost", "-keyout", "server.key", "-out", "server.csr")
openssl("x509", "-req", "-in", "server.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
        "-CAcreateserial", "-out", "server.pem", "-days", "1",
        "-extfile", "test.cnf", "-extensions", "server")
upstream = urlsplit(sys.argv[1])
assert upstream.hostname == "127.0.0.1"


class Proxy(BaseHTTPRequestHandler):
    def do_POST(self):
        if not self.path.startswith("/private/api/v0/") or self.headers.get("X-Admin-Key") != "test-admin":
            return self.send_error(403)
        backend = HTTPConnection(upstream.hostname, upstream.port, timeout=10)
        try:
            backend.request("POST", self.path[len("/private"):])
            response = backend.getresponse()
            self.send_response(response.status)
            self.end_headers()
            self.wfile.write(response.read())
        finally:
            backend.close()

    def log_message(self, *_):
        pass


context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain("server.pem", "server.key")
with HTTPServer(("127.0.0.1", 0), Proxy) as server:
    server.socket = context.wrap_socket(server.socket, server_side=True)
    print(server.server_port)
    server.serve_forever()
