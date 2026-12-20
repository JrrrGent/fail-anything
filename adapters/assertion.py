"""Run a trusted state check in a clean interpreter, without target hooks."""
import runpy
import sys

try:
    runpy.run_path(sys.argv[1], run_name="__main__")
except AssertionError:
    print("\nFAIL_ANYTHING_CHECK_FAILED", flush=True)
    sys.exit(1)
else:
    print("\nFAIL_ANYTHING_CHECK_PASSED", flush=True)
