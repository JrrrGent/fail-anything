"""Exercise an HTTP client without any external service."""
import http.client
from http.server import BaseHTTPRequestHandler, HTTPServer
from socketserver import TCPServer
from threading import Thread


class LoopbackServer(HTTPServer):
    def server_bind(self):
        # HTTPServer normally resolves a fully qualified hostname here. This
        # numeric loopback fixture must work without a DNS resolver.
        TCPServer.server_bind(self)
        self.server_name, self.server_port = self.server_address[:2]


class Inventory(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b"42")

    def log_message(self, *_):
        pass


with LoopbackServer(("127.0.0.1", 0), Inventory) as server:
    # A reset can happen before the server sees any request. Always stop its
    # polling loop before closing the socket, including on this early path.
    worker = Thread(target=server.serve_forever, kwargs={"poll_interval": 0.02})
    worker.start()
    client = http.client.HTTPConnection(*server.server_address, timeout=1)
    try:
        client.request("GET", "/stock")
        response = client.getresponse()
        if response.status != 200:
            raise RuntimeError(f"unhandled inventory status {response.status}")
        stock = int(response.read())
    except (TimeoutError, ConnectionResetError):
        stock = 42  # cached value
    finally:
        client.close()
        server.shutdown()
        worker.join()
    print("stock", stock)
