// SPDX-License-Identifier: MIT
// Linked only with the digest-pinned AuroraFirmware conversion sources.
// The front end admits a single board identity and validates the output.
import Foundation

// Limits used by the pinned AuroraFirmware Recipe.swift module.
let segmentBytes = 1_048_576
let maxFileBytes = 64 << 20

struct FirmwareInputs: Decodable {
    let machine: String
    let chip: UInt64
    let kernel: Data
    let trackpad: Data?
    let centauri: Data?
    let ticket: Data?
    let radioBoards: [String]
    let wifi: [String: Data]
    let bluetooth: [String: Data]
    let wifiLinks: [String: String]
    let bluetoothLinks: [String: String]
}

@main
struct ConvertFirmware {
    static func convert(_ request: FirmwareInputs) throws -> Data {
        let machine = request.machine
        let kernel = try FirmwareImage.decode(request.kernel)
        try require(kernel.type == "krnl", "Expected the selected kernel collection.")
        var files = [FirmwarePackageInput]()
        func add(_ map: [String: Data], _ source: String) {
            for name in map.keys.sorted() {
                files.append(FirmwarePackageInput(name: name, bytes: map[name]!, source: source))
            }
        }
        add(try FirmwareImage.controllerFirmware(in: kernel.bytes), "stub:kernel")
        // ProRes tables are optional and vary by chip and firmware release.
        for external in [false, true] {
            if let name = ProResInitFirmware.name(forChipID: request.chip, standalone: external),
               let data = try? ProResInitFirmware.extract(
                   from: kernel.bytes, chipID: request.chip, standalone: external) {
                add([name: data], "stub:kernel")
            }
        }
        if let raw = request.trackpad {
            let hid = try MultitouchFirmware.convert(raw, machine: machine)
            try require(!hid.isEmpty, "No matching multitouch interface.")
            add(hid, "stub:preboot")
        }
        if let image = request.centauri, let ticket = request.ticket {
            let name = CentauriFirmware.firmwareName(machine: machine)
            let firmware = try CentauriFirmware.personalize(image: image, ticket: ticket)
            var names = [name: firmware]
            // The J873g DT and the T8152 driver fallback use different names.
            // Both must point at the same image with the J873g's own ticket.
            if machine == "j873g" {
                names["apple/centauri/j873g-ftab.bin"] = firmware
            }
            add(names, "stub:preboot")
        } else if !request.wifi.isEmpty || !request.bluetooth.isEmpty {
            let wifi = try BroadcomFirmware.wifi(request.wifi, links: request.wifiLinks)
            let bt = try BroadcomFirmware.bluetooth(request.bluetooth, links: request.bluetoothLinks)
            try require(!wifi.isEmpty && !bt.isEmpty, "Incomplete Broadcom inputs.")
            // DCP, CPU generation and Wi-Fi module vendor vary independently.
            // Test all antenna aliases for the actual radio board where known.
            var boards = Set(request.radioBoards)
            var known = BroadcomFirmware.m4ProMaxWiFi
            known["j704"] = ("4388c2", "linosa")
            if let expected = known[machine] {
                try require(boards.isEmpty || boards.contains(expected.board),
                            "Radio identifier differs from this Mac's device tree.")
                boards.insert(expected.board)
                let missing = BroadcomFirmware.missingWiFi(
                    wifi, chip: expected.chip, board: expected.board)
                    + BroadcomFirmware.missingBluetooth(
                        bt, chip: expected.chip, board: expected.board)
                try require(missing.isEmpty, "Incomplete Wi-Fi or Bluetooth package for " + machine)
            }
            for board in boards {
                try require(BroadcomFirmware.carriesWiFi(wifi, board: board),
                            "No Wi-Fi firmware for the radio in the device tree.")
            }
            add(wifi, "system:radio")
            add(bt, "system:radio")
        }
        let package = try FirmwarePackageBuilder.build(files)
        return try PropertyListSerialization.data(
            fromPropertyList: ["firmware.cpio": package.cpio, "manifest.txt": package.manifest],
            format: .binary, options: 0)
    }

    static func main() {
        do {
            let request = try PropertyListDecoder().decode(
                FirmwareInputs.self, from: FileHandle.standardInput.readDataToEndOfFile())
            try FileHandle.standardOutput.write(contentsOf: convert(request))
        } catch {
            FileHandle.standardError.write(Data("Firmware conversion failed. \(error.localizedDescription)\n".utf8))
            exit(1)
        }
    }
}
