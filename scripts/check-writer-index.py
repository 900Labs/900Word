#!/usr/bin/env python3
"""Exercise Writer's explicit Update Index on the generated 900Word reports."""

import argparse
from pathlib import Path
import subprocess
import tempfile
import time
import uuid

import uno
from com.sun.star.beans import PropertyValue
from com.sun.star.connection import NoConnectException


def prop(name, value):
    item = PropertyValue()
    item.Name, item.Value = name, value
    return item


def update_report(desktop, source, output):
    # Work on an untitled copy and disable macros, external updates and interaction.
    options = (
        prop("AsTemplate", True),
        prop("Hidden", True),
        prop("Silent", True),
        prop("MacroExecutionMode", 0),
        prop("UpdateDocMode", 0),
    )
    document = desktop.loadComponentFromURL(source.as_uri(), "_blank", 0, options)
    if document is None:
        raise RuntimeError(f"Cannot load generated report {source.name}")
    try:
        indexes = document.getDocumentIndexes()
        if indexes.Count != 1:
            raise RuntimeError(f"Expected one Writer index in {source.name}")
        index = indexes.getByIndex(0)
        # Keep the existing review data, without creating a third revision.
        recording = document.RecordChanges
        document.RecordChanges = False
        paragraphs = document.Text.createEnumeration()
        renamed = 0
        while paragraphs.hasMoreElements():
            paragraph = paragraphs.nextElement()
            if (paragraph.supportsService("com.sun.star.text.Paragraph")
                    and paragraph.OutlineLevel == 2 and paragraph.String == "Survey window"):
                document.Text.insertString(paragraph.End, " for June", False)
                renamed += 1
        if renamed != 1 or "Survey window for June" in index.Anchor.String:
            raise RuntimeError("The test needs a renamed heading and an unchanged index")
        index.update()
        if "Survey window for June" not in index.Anchor.String:
            raise RuntimeError("Writer did not regenerate the heading link")
        document.RecordChanges = recording
        document.storeAsURL(output.as_uri(), (prop("FilterName", "writer8"), prop("Overwrite", False)))
        print(f"Updated {output.name}")
    finally:
        document.close(True)


def connect(pipe, process):
    context = uno.getComponentContext()
    resolver = context.ServiceManager.createInstanceWithContext(
        "com.sun.star.bridge.UnoUrlResolver", context
    )
    for _ in range(80):
        if process.poll() is not None:
            raise RuntimeError("Writer exited before the local bridge was ready")
        try:
            remote = resolver.resolve(f"uno:pipe,name={pipe};urp;StarOffice.ComponentContext")
            return remote.ServiceManager.createInstanceWithContext("com.sun.star.frame.Desktop", remote)
        except NoConnectException:
            time.sleep(0.25)
    raise RuntimeError("Could not start the private Writer instance")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("samples", type=Path, help="directory of generated original ODTs")
    parser.add_argument("output", type=Path, help="new directory for the two updated copies")
    args = parser.parse_args()
    sources = [args.samples.resolve() / f"900word-{name}-sample.odt"
               for name in ("review-fidelity", "curated")]
    if not all(path.is_file() for path in sources):
        parser.error("generate the review and curated ODTs with word-fixtures first")
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    pipe = "word_index_" + uuid.uuid4().hex
    with tempfile.TemporaryDirectory(prefix="word-index-") as profile:
        process = subprocess.Popen([
            "soffice", "-env:UserInstallation=" + Path(profile).resolve().as_uri(),
            "--headless", "--norestore", "--nofirststartwizard",
            f"--accept=pipe,name={pipe};urp;StarOffice.ServiceManager",
        ])
        try:
            desktop = connect(pipe, process)
            for source in sources:
                update_report(desktop, source, output / source.name)
            desktop.terminate()
        finally:
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.terminate()
                process.wait(timeout=10)


if __name__ == "__main__":
    main()
