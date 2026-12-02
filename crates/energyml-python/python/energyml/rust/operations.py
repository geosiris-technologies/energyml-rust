"""Create objects with the operations of `energyml-build`, by name.

    from energyml.rust.operations import create, describe, operations, plan

    [one["name"] for one in operations()][:3]       # what exists, as `energyml create --list --json`
    describe("crs")["needs"]                        # what one operation asks
    plan("crs", choices={"epsg": 2154})             # what it would make - writes nothing
    create("crs", choices={"epsg": 2154}, out="model.epc")

**One door, and nothing written per operation.** Every operation of the Rust
registry - about eighty-five today, and every one added tomorrow - is reachable
through these four functions, because an operation declares what it takes and
what it asks and the library plans and writes it. This is the door
`energyml create` opens on the command line, with the same rules: the format of
an input is decided by the same code, the identities are derived (two runs of
the same inputs write the same uuids), and the Activity and its
ActivityTemplate are written into the package as the command line writes them.

An input is a dictionary, ``{"slot": ..., "source": ..., "path": ...}`` or
``{"slot": ..., "source": ..., "bytes": ...}``. **``source`` is the label the
activity records** as ``inputFile`` (``"<slot>: <source>"``): give the
catalogue's record id (``opendes:dataset--File.TabularData:abc123``) for a file
a workflow downloaded, not the temporary path it was saved under. Bytes have
no file name, and the format is decided by the name, so give ``"name":
"wells.csv"`` when ``source`` is not one; ``"content_type"`` is optional.
``"path": "model.epc#<uuid>"`` takes an object of a package as the input.

``choices`` is a dictionary name -> JSON value (``{"epsg": 2154}``), what
``--set`` settles on the command line.

An address is not fetched here: download it and pass the bytes.
"""

from ._core import (
    operation_create as create,
    operation_describe as describe,
    operation_plan as plan,
    operations_list as operations,
)

__all__ = ["create", "describe", "operations", "plan"]
