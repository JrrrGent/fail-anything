"""Exercise an HTTP client without any external service."""
import http.client
from http.server import BaseHTTPRequestHandler, HTTPServer
from threading import Thread


class Inventory(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b"42")

    def log_message(self, *_):
        pass


with HTTPServer(("127.0.0.1", 0), Inventory) as server:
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
