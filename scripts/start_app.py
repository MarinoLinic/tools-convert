"""Entry point for the console-free Windows executable."""

import sys

from file_convert.gui import open_app

if __name__ == "__main__":
    raise SystemExit(open_app(sys.argv[1:]))
