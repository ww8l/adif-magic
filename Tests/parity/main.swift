// Prints everything the Swift core does to each file in a folder, one report per file.
// crates/core/examples/parity.rs prints the same thing; Scripts/parity.sh compares them.
import ADIFKit
import Foundation
import POTAKit

let folder = URL(fileURLWithPath: CommandLine.arguments[1])
let output = URL(fileURLWithPath: CommandLine.arguments[2])

func show(_ text: String?) -> String {
    guard let text else { return "nil" }
    let escaped = text.unicodeScalars.map { scalar in
        (0x20...0x7E).contains(scalar.value) && scalar != "\\"
            ? String(scalar) : "\\{\(String(scalar.value, radix: 16))}"
    }
    return "'" + escaped.joined() + "'"
}

func show(_ kind: ADIFWarning.Kind) -> String {
    switch kind {
    case .lengthInterpretedAsBytes(let f, let d, let a): "bytes \(show(f)) \(d) \(a)"
    case .lengthMismatch(let f, let d, let r): "mismatch \(show(f)) \(d) \(r)"
    case .unparseableLength(let f, let d, let r): "unparseable \(show(f)) \(show(d)) \(r)"
    case .unexpectedTextBetweenFields(let t): "between \(show(t))"
    case .resynchronized(let s): "resync \(s)"
    case .truncatedFinalRecord(let c): "truncated \(c)"
    case .truncatedTag: "tag"
    case .duplicateFieldInRecord(let f): "duplicate \(show(f))"
    }
}

for name in try FileManager.default.contentsOfDirectory(atPath: folder.path).sorted() {
    var lines: [String] = []
    func out(_ label: String, _ text: String) { lines.append("\(label) \(text)") }

    do {
        let d = try ADIFParser.parse(Data(contentsOf: folder.appendingPathComponent(name)))
        func written(_ document: ADIFDocument) -> String {
            show(String(decoding: ADIFWriter.write(document), as: UTF8.self))
        }
        func with(_ records: [ADIFRecord]) -> String {
            var copy = d
            copy.records = records
            return written(copy)
        }

        out("header", show(d.header))
        out("bom", "\(d.byteOrderMark) unterminated \(d.endsWithoutFinalSeparator)")
        for w in d.warnings { out("warning", "\(w.byteOffset) \(show(w.kind))") }
        out("suppressed", "\(d.suppressedWarnings)")
        for (row, r) in d.records.enumerated() {
            out("record", "\(row) \(show(r.terminatorSpelling)) \(show(r.trailingText)) \(r.isTruncated)")
            for f in r.fields {
                out("field", [f.spelling, f.value, f.lengthSpelling, f.typeSpelling, f.trailingText]
                    .map(show).joined(separator: " "))
            }
        }
        out("written", written(d))

        let columns = d.columnNames
        out("columns", columns.map(show).joined(separator: " "))
        for c in columns.prefix(6) {
            out("sorted up \(show(c))", with(d.recordsSorted(byColumn: c, ascending: true)))
            out("sorted down \(show(c))", with(d.recordsSorted(byColumn: c, ascending: false)))
            out("without \(show(c))", with(d.recordsByDeletingColumn(c)))
            out("duplicates \(show(c))", d.duplicateRows(matching: [c]).map(String.init).joined(separator: " "))
        }
        let all = IndexSet(d.records.indices)
        for text in ["W1", "e", "ss", "8", "us-1234", "FT8", "O"] {
            out("find \(text)", d.find(text).rows.map(String.init).joined(separator: " "))
            out("replace \(text)", with(d.recordsByReplacing(text, with: "Zz", inRecordsAt: all)))
            out("erase \(text)", with(d.recordsByReplacing(text, with: "", inRecordsAt: all)))
        }
        for row in d.records.indices.prefix(3) {
            for c in columns.prefix(4) + ["MY_SIG_INFO"] {
                for value in ["", "Jörg"] {
                    let edited = d.recordBySettingValue(value, forColumn: c, inRecordAt: row)
                    out("set \(row) \(show(c)) \(show(value))",
                        edited.map { r in with(d.records.enumerated().map { $0 == row ? r : $1 }) } ?? "nil")
                }
            }
        }
        for replace in [false, true] {
            let parks = ParkReference.list(from: "US-1234, VE-5093")
            for o in POTAStamp.split(d, into: parks, replacingExistingReferences: replace,
                                     alsoWriteProgramField: replace) {
                out("split \(replace) \(o.park.text)", written(o.document))
            }
        }
        out("callsign", show(POTAFilename.callsign(in: d)))
        out("date", show(POTAFilename.earliestDate(in: d)))
    } catch ADIFParseError.invalidUTF8(let offset) {
        out("invalid", "\(offset)")
    }
    try (lines.joined(separator: "\n") + "\n")
        .write(to: output.appendingPathComponent(name), atomically: false, encoding: .utf8)
}
