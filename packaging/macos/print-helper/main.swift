import Foundation
import AppKit
import PDFKit

func fail(_ message: String) -> Never {
    let line = "openpaintr-print-helper: \(message)\n"
    FileHandle.standardError.write(Data(line.utf8))
    exit(1)
}

// Parse `--title <title> <pdf-path>`.
var title: String? = nil
var pdfPath: String? = nil
let arguments = Array(CommandLine.arguments.dropFirst())
var index = 0
while index < arguments.count {
    let argument = arguments[index]
    if argument == "--title" {
        guard index + 1 < arguments.count, !arguments[index + 1].isEmpty else {
            fail("missing document title after --title")
        }
        title = arguments[index + 1]
        index += 2
    } else if argument.hasPrefix("--title=") {
        let value = String(argument.dropFirst("--title=".count))
        guard !value.isEmpty else {
            fail("missing document title after --title")
        }
        title = value
        index += 1
    } else if pdfPath == nil {
        pdfPath = argument
        index += 1
    } else {
        fail("unexpected argument: \(argument)")
    }
}

guard let title, !title.isEmpty else {
    fail("missing required --title <document-title>")
}
guard let pdfPath, !pdfPath.isEmpty else {
    fail("missing required <pdf-path>")
}

// Present the print panel without leaving a Dock icon.
NSApplication.shared.setActivationPolicy(.accessory)

let pdf = PDFDocument(url: URL(fileURLWithPath: pdfPath))
guard let pdf else {
    fail("could not load PDF: \(pdfPath)")
}

let printInfo = NSPrintInfo.shared.copy() as? NSPrintInfo
guard let printInfo else {
    fail("could not copy shared print info")
}
printInfo.isHorizontallyCentered = true
printInfo.isVerticallyCentered = true
printInfo.scalingFactor = 1.0

guard let operation = pdf.printOperation(
    for: printInfo,
    scalingMode: .pageScaleNone,
    autoRotate: true
) else {
    fail("could not create print operation for PDF: \(pdfPath)")
}

operation.jobTitle = title
operation.showsPrintPanel = true
operation.showsProgressPanel = true

// Top-level code runs on the main thread, so the modal print panel
// can be presented cleanly here.
if operation.run() {
    exit(0)
} else {
    exit(2)
}
