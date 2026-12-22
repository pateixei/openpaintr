# Print helpers

Isolated native print helpers used to send documents to a printer.
They are separate from the Rust application and are not required to build it.

## macOS helper

Source: `packaging/macos/print-helper/main.swift`

CLI contract:

```sh
openpaintr-print-helper --title <document-title> <pdf-path>
```

The helper loads the PDF, presents the macOS print panel, and prints it.

Build (macOS 13+, Apple Silicon & Intel):

```sh
swiftc -O -framework AppKit -framework PDFKit packaging/macos/print-helper/main.swift -o openpaintr-print-helper
```

## Windows helper

Source: `packaging/windows/print-helper/Program.cs` and
`packaging/windows/print-helper/openpaintr-print-helper.csproj`

CLI contract:

```sh
openpaintr-print-helper.exe --title <document-title> --dpi-x <f64> --dpi-y <f64> <png-path>
```

The helper loads the PNG, presents the Windows print dialog, and prints the
image at the given DPI (default 96.0 when a DPI value is missing, invalid, or
non-positive), scaling it down to fit the printable area without upscaling.

Build (.NET 8):

```sh
dotnet publish packaging/windows/print-helper/openpaintr-print-helper.csproj -c Release
```

## Exit codes

Both helpers use the same exit codes:

| Exit code | Meaning |
|---|---|
| `0` | Print job sent/completed |
| `2` | User cancelled the print panel/dialog |
| `1` | Error (a concise English diagnostic is written to `stderr`) |
