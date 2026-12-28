#if DEBUG
import SwiftUI

/// PCs to try the app as, after the ones people reported (docs/hardware.md in summythq/anathema) and the corners
/// around them. Debug builds only.
struct Preset {
    var name: String
    var kind: PCKind
    var processor: String
    var graphics: [(String, Works)]
    var wifi: (String, Works)?
    var ethernet: (String, Works)?
    var sound: (String, Works)?
    var usb: Works = .works
    var memoryGB: Int64 = 16
    var driveGB: Int64 = 500
    var temperature: Int? = 45
    var fan: Int? = 900
    var systems: [String] = ["Windows"]


    var parts: [Part] {
        func part(_ name: String, _ model: String, _ symbol: String, _ works: Works, off: Bool = false) -> Part {
            Part(name, model, symbol, .gray, works, about: "What \(name.lowercased()) does.",
                 problem: works == .works ? nil : "This doesn't fully work yet.", canTurnOff: off)
        }
        var all = [part("Processor", processor, "cpu", .works)]
        all += graphics.map { part("Graphics", $0.0, "display", $0.1) }
        if let wifi { all.append(part("Wi-Fi", wifi.0, "wifi", wifi.1)) }
        if let ethernet { all.append(part("Ethernet", ethernet.0, "cable.connector", ethernet.1, off: true)) }
        if let sound { all.append(part("Sound", sound.0, "speaker.wave.2.fill", sound.1, off: true)) }
        all.append(part("USB", "Keyboards, mice and drives", "externaldrive.fill", usb))
        return all
    }
}


extension Demo {
    /// Makes the demo this PC. Everything a person did is as on a fresh start.
    func apply(_ preset: Preset) {
        kind = preset.kind
        customName = preset.name
        hardware = preset.parts
        memory = Memory(used: preset.memoryGB * 1_073_741_824 * 2 / 5, total: preset.memoryGB * 1_073_741_824)
        drive = preset.driveGB * 1_000_000_000
        temperature = preset.temperature
        fan = preset.fan
        otherSystems = preset.systems
        startWith = startChoices[0]
    }

    convenience init(_ preset: Preset) {
        self.init()
        apply(preset)
    }
}

extension Preset {
    static let all: [Preset] = {
        let hd4600 = ("Intel HD Graphics 4600", Works.partly), uhd630 = ("Intel UHD Graphics 630", Works.partly)
        let rtx3050 = ("NVIDIA GeForce RTX 3050 6 GB", Works.partly), rx550 = ("AMD Radeon 550", Works.partly)
        let i217 = ("Intel I217-LM", Works.works), rtl8111 = ("Realtek RTL8111", Works.works), rtl8125 = ("Realtek RTL8125B 2.5G", Works.notYet)
        let alc = ("Realtek ALC3220", Works.works), hdmi = ("HDMI audio only", Works.notYet)
        let bcm = ("Broadcom BCM43228", Works.notYet), ax200 = ("Intel Wi-Fi 6 AX200", Works.notYet)
        return [
            Preset(name: "Dell OptiPlex 9020", kind: .tower, processor: "Intel Core i5-4570", graphics: [hd4600], wifi: bcm, ethernet: i217, sound: alc),
            Preset(name: "Gigabyte B550I AORUS PRO AX", kind: .tower, processor: "AMD Ryzen 5 5600G", graphics: [("AMD Radeon Graphics", .partly)], wifi: ax200, ethernet: rtl8125, sound: alc, memoryGB: 32, driveGB: 1000),
            Preset(name: "Gigabyte B550 EAGLE WIFI6", kind: .tower, processor: "AMD Ryzen 5 5500", graphics: [rtx3050], wifi: ax200, ethernet: rtl8111, sound: alc, memoryGB: 32, driveGB: 240),
            Preset(name: "BIOSTAR A520MHP", kind: .tower, processor: "AMD Ryzen 3 4100", graphics: [rx550], wifi: nil, ethernet: rtl8111, sound: alc, memoryGB: 8, driveGB: 120),
            Preset(name: "Custom PC, i9-10900", kind: .tower, processor: "Intel Core i9-10900", graphics: [("NVIDIA GeForce RTX 2070 SUPER", .partly), uhd630], wifi: nil, ethernet: rtl8111, sound: alc, memoryGB: 64, driveGB: 2000),
            Preset(name: "Gigabyte Z390 AORUS PRO WIFI", kind: .tower, processor: "Intel Core i9-9900K", graphics: [uhd630], wifi: ax200, ethernet: i217, sound: alc, memoryGB: 128, driveGB: 8000, systems: ["Windows", "Linux"]),
            Preset(name: "Dell XPS 8700", kind: .tower, processor: "Intel Core i7-4790", graphics: [("NVIDIA GeForce GTX 750 Ti", .partly)], wifi: bcm, ethernet: rtl8111, sound: alc, systems: ["Linux"]),
            Preset(name: "HP ProDesk 400 G5", kind: .mini, processor: "Intel Core i5-8500T", graphics: [uhd630], wifi: nil, ethernet: rtl8111, sound: alc, memoryGB: 8, driveGB: 256),
            Preset(name: "Intel NUC8i5BEH", kind: .mini, processor: "Intel Core i5-8259U", graphics: [("Intel Iris Plus Graphics 655", .partly)], wifi: ("Intel Wireless-AC 9560", .notYet), ethernet: ("Intel I219-V", .works), sound: alc, memoryGB: 16),
            Preset(name: "Lenovo ThinkCentre M720q", kind: .mini, processor: "Intel Core i3-8100T", graphics: [uhd630], wifi: nil, ethernet: i217, sound: nil, memoryGB: 4, driveGB: 120, temperature: nil, fan: nil, systems: []),
            Preset(name: "Beelink Mini S", kind: .mini, processor: "Intel Celeron N5095", graphics: [("Intel UHD Graphics", .notYet)], wifi: ("Realtek RTL8821CE", .notYet), ethernet: rtl8125, sound: hdmi, usb: .partly, memoryGB: 8, temperature: nil, systems: []),
            Preset(name: "HP laptop 15-bs0xx", kind: .laptop, processor: "Intel Core i5-7200U", graphics: [("Intel HD Graphics 620", .partly)], wifi: ("Realtek RTL8723BE", .notYet), ethernet: rtl8111, sound: ("Realtek ALC236", .works), memoryGB: 8, driveGB: 1000),
            Preset(name: "ASUS Vivobook M513UA", kind: .laptop, processor: "AMD Ryzen 5 5500U", graphics: [("AMD Radeon Graphics", .partly)], wifi: ("MediaTek MT7921", .notYet), ethernet: nil, sound: ("Realtek ALC256", .partly), memoryGB: 8, fan: nil),
            Preset(name: "Lenovo ThinkPad T14s Gen 2", kind: .laptop, processor: "AMD Ryzen 7 PRO 5850U", graphics: [("AMD Radeon Graphics", .partly)], wifi: ax200, ethernet: nil, sound: alc, memoryGB: 16, systems: ["Linux"]),
            Preset(name: "ThinkPad T480s", kind: .laptop, processor: "Intel Core i5-8350U", graphics: [("Intel UHD Graphics 620", .partly)], wifi: ("Intel Wireless-AC 8265", .notYet), ethernet: ("Intel I219-LM", .works), sound: ("Realtek ALC257", .works), systems: ["Windows", "Linux"]),
            Preset(name: "HP 14 inch Laptop", kind: .laptop, processor: "Intel Core 3 100U", graphics: [("Intel Graphics", .notYet)], wifi: ("Realtek RTL8852BE", .notYet), ethernet: nil, sound: ("Intel Smart Sound", .notYet), usb: .partly, memoryGB: 8, temperature: nil, fan: nil),
            Preset(name: "ASUS ROG Flow X13", kind: .laptop, processor: "AMD Ryzen 9 5900HS", graphics: [("NVIDIA GeForce RTX 3050 Ti", .notYet), ("AMD Radeon Graphics", .partly)], wifi: ax200, ethernet: nil, sound: ("Realtek ALC285", .partly), memoryGB: 16, driveGB: 1000, systems: ["Linux"]),
            Preset(name: "Acer Nitro ANV15-51", kind: .laptop, processor: "Intel Core i5-13420H", graphics: [("NVIDIA GeForce RTX 4050", .notYet), ("Intel UHD Graphics", .notYet)], wifi: ax200, ethernet: rtl8125, sound: hdmi, memoryGB: 16),
            Preset(name: "Lenovo Legion Pro 7 16IAX10H", kind: .laptop, processor: "AMD Ryzen 9 9955HX3D", graphics: [("NVIDIA GeForce RTX 5080", .notYet)], wifi: ("Intel Wi-Fi 7 BE200", .notYet), ethernet: rtl8125, sound: hdmi, usb: .notYet, memoryGB: 64, driveGB: 2000),
            Preset(name: "HP Pavilion x360 11-ab047TU", kind: .laptop, processor: "Intel Pentium N3710", graphics: [("Intel HD Graphics 405", .notYet)], wifi: ("Intel Wireless-AC 3168", .notYet), ethernet: nil, sound: nil, usb: .partly, memoryGB: 4, driveGB: 500, temperature: nil, fan: nil),
            Preset(name: "MacBook Pro 16 inch 2019", kind: .laptop, processor: "Intel Core i9-9980HK", graphics: [("AMD Radeon Pro 5500M", .partly), uhd630], wifi: ("Broadcom BCM4364", .notYet), ethernet: nil, sound: ("Apple T2 audio", .notYet), memoryGB: 32, driveGB: 1000, systems: []),
            Preset(name: "Dell Latitude E7470", kind: .laptop, processor: "Intel Core i5-6300U", graphics: [("Intel HD Graphics 520", .partly)], wifi: ("Intel Wireless-AC 8260", .notYet), ethernet: ("Intel I219-LM", .works), sound: ("Realtek ALC293", .works), memoryGB: 8, driveGB: 256, systems: ["Windows", "Linux", "OpenCore"]),
            Preset(name: "HP All-in-One 24-f0xx", kind: .allInOne, processor: "Intel Core i5-9400T", graphics: [uhd630], wifi: ("Realtek RTL8821CE", .notYet), ethernet: rtl8111, sound: ("Realtek ALC236", .works), memoryGB: 8, driveGB: 1000),
            Preset(name: "Lenovo IdeaCentre AIO 3", kind: .allInOne, processor: "AMD Ryzen 3 4300U", graphics: [("AMD Radeon Graphics", .partly)], wifi: ax200, ethernet: rtl8111, sound: alc, memoryGB: 8, systems: []),
            Preset(name: "Dell OptiPlex 7480 AIO", kind: .allInOne, processor: "Intel Core i7-10700", graphics: [uhd630], wifi: nil, ethernet: ("Intel I219-LM", .works), sound: alc, memoryGB: 32, temperature: nil),
            Preset(name: "Your PC", kind: .unknown, processor: "AMD Ryzen 5 2600", graphics: [rx550], wifi: nil, ethernet: rtl8111, sound: alc),
            Preset(name: "To Be Filled By O.E.M.", kind: .unknown, processor: "Intel(R) Core(TM) i7-2600 CPU @ 3.40GHz", graphics: [("NVIDIA GeForce GT 710", .notYet)], wifi: nil, ethernet: rtl8111, sound: alc, memoryGB: 4, driveGB: 120, temperature: nil, fan: nil),
            Preset(name: "ASUSTeK COMPUTER INC. ROG STRIX X670E-E GAMING WIFI Special Edition System Product Name", kind: .tower, processor: "AMD Ryzen Threadripper PRO 7995WX 96-Cores Processor with Radeon Graphics", graphics: [("NVIDIA GeForce RTX 4090 SUPER Founders Edition 24 GB GDDR6X Dual Slot Cooler", .notYet)], wifi: ("Qualcomm FastConnect 7800 Wi-Fi 7 High Band Simultaneous Network Adapter", .notYet), ethernet: ("Marvell AQtion 10Gbit Network Adapter with Precision Time Protocol", .notYet), sound: ("Realtek ALC4082 High Definition Audio Codec with ESS SABRE9219 DAC", .partly), memoryGB: 128, driveGB: 8000, temperature: 99, fan: 4200, systems: ["Windows 11 Pro for Workstations", "Ubuntu 24.04.1 LTS (Noble Numbat)"]),
            Preset(name: "Everything Works", kind: .tower, processor: "Intel Core i5-4590", graphics: [("Intel HD Graphics 4600", .works)], wifi: ("Apple BCM94360", .works), ethernet: i217, sound: alc, systems: []),
            Preset(name: "Nothing Works", kind: .unknown, processor: "Intel Atom x5-Z8350", graphics: [("Intel HD Graphics 400", .notYet)], wifi: ("Realtek RTL8723BS", .notYet), ethernet: ("Unknown network card", .notYet), sound: ("Unknown sound", .broken), usb: .broken, memoryGB: 4, driveGB: 120, temperature: nil, fan: nil, systems: []),
            Preset(name: "PC with no cards at all", kind: .unknown, processor: "Intel Core i3-4130", graphics: [], wifi: nil, ethernet: nil, sound: nil, memoryGB: 4, driveGB: 120, temperature: nil, fan: nil, systems: []),
            Preset(name: "Three systems", kind: .tower, processor: "Intel Core i7-8700", graphics: [uhd630, rx550], wifi: nil, ethernet: i217, sound: alc, memoryGB: 32, driveGB: 4000, systems: ["Windows", "Ubuntu", "Fedora"]),
        ]
    }()

    static func named(_ start: String) -> Preset { all.first { $0.name.hasPrefix(start) }! }
}
#endif
