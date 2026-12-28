import Foundation
import IOKit
import Darwin

/// How busy this PC is at one moment. Everything here is read from the running system, nothing is made up.
struct Load: Sendable {
    var date = Date.now
    /// 0 to 1, over all cores since the reading before.
    var processor = 0.0
    var memoryUsed: Int64 = 0
    var swap: Int64 = 0
    /// macOS' own word: 1 normal, 2 getting tight, 4 critical.
    var pressure = 1
    /// 0 to 1. Nil when the graphics driver doesn't say.
    var graphics: Double?
    /// Bytes a second.
    var diskRead = 0.0, diskWrite = 0.0, received = 0.0, sent = 0.0
    var hot = false

    var slow: Bool { processor > 0.9 || pressure > 1 || hot }
}

/// Reads the counters. The kernel keeps them anyway, so one reading costs well under a millisecond.
final class LoadReader {
    static let memoryTotal = Int64(ProcessInfo.processInfo.physicalMemory)

    private struct Counters { var busy: UInt64 = 0, all: UInt64 = 0, read: UInt64 = 0, written: UInt64 = 0, received: UInt64 = 0, sent: UInt64 = 0, at = 0.0 }
    private var last: Counters?
    private var processes: [pid_t: UInt64] = [:]
    private var processesAt = 0.0

    /// Nil the first time: a rate needs two readings.
    func read() -> Load? {
        var now = Counters(), load = Load()
        now.at = ProcessInfo.processInfo.systemUptime
        (now.busy, now.all) = ticks()
        (now.read, now.written) = drives()
        (now.received, now.sent) = network()
        load.memoryUsed = memory()
        load.pressure = Int(number("kern.memorystatus_vm_pressure_level") ?? 1)
        var swap = xsw_usage(), size = MemoryLayout<xsw_usage>.size
        if sysctlbyname("vm.swapusage", &swap, &size, nil, 0) == 0 { load.swap = Int64(swap.xsu_used) }
        load.graphics = graphics()
        load.hot = ProcessInfo.processInfo.thermalState.rawValue >= ProcessInfo.ThermalState.serious.rawValue
        defer { last = now }
        guard let last, now.at > last.at, now.all > last.all else { return nil }
        let seconds = now.at - last.at
        func rate(_ a: UInt64, _ b: UInt64) -> Double { a >= b ? Double(a - b) / seconds : 0 }      // a drive or a card that went away counts back
        load.processor = Double(now.busy &- last.busy) / Double(now.all - last.all)
        load.diskRead = rate(now.read, last.read); load.diskWrite = rate(now.written, last.written)
        load.received = rate(now.received, last.received); load.sent = rate(now.sent, last.sent)
        return load
    }

    private func ticks() -> (busy: UInt64, all: UInt64) {
        var info = host_cpu_load_info(), count = mach_msg_type_number_t(MemoryLayout<host_cpu_load_info>.stride / MemoryLayout<integer_t>.stride)
        let host = mach_host_self(); defer { mach_port_deallocate(mach_task_self_, host) }
        let ok = withUnsafeMutablePointer(to: &info) { $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { host_statistics(host, HOST_CPU_LOAD_INFO, $0, &count) } }
        guard ok == KERN_SUCCESS else { return (0, 0) }
        let t = info.cpu_ticks, busy = UInt64(t.0) + UInt64(t.1) + UInt64(t.3)
        return (busy, busy + UInt64(t.2))
    }

    /// What Activity Monitor calls Memory Used: apps, wired and compressed.
    private func memory() -> Int64 {
        var info = vm_statistics64(), count = mach_msg_type_number_t(MemoryLayout<vm_statistics64>.stride / MemoryLayout<integer_t>.stride)
        let host = mach_host_self(); defer { mach_port_deallocate(mach_task_self_, host) }
        let ok = withUnsafeMutablePointer(to: &info) { $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { host_statistics64(host, HOST_VM_INFO64, $0, &count) } }
        guard ok == KERN_SUCCESS else { return 0 }
        let pages = Int64(info.internal_page_count) - Int64(info.purgeable_count) + Int64(info.wire_count) + Int64(info.compressor_page_count)
        return max(0, pages) * Int64(getpagesize())
    }

    private func number(_ name: String) -> Int32? {
        var value: Int32 = 0, size = MemoryLayout<Int32>.size
        return sysctlbyname(name, &value, &size, nil, 0) == 0 ? value : nil
    }

    private func each(_ kind: String, _ body: (io_registry_entry_t) -> Void) {
        var found: io_iterator_t = 0
        guard IOServiceGetMatchingServices(kIOMainPortDefault, IOServiceMatching(kind), &found) == KERN_SUCCESS else { return }
        defer { IOObjectRelease(found) }
        while case let entry = IOIteratorNext(found), entry != 0 { body(entry); IOObjectRelease(entry) }
    }

    private func drives() -> (UInt64, UInt64) {
        var read: UInt64 = 0, written: UInt64 = 0
        each("IOBlockStorageDriver") { entry in
            guard let s = IORegistryEntryCreateCFProperty(entry, "Statistics" as CFString, nil, 0)?.takeRetainedValue() as? [String: Any] else { return }
            read += (s["Bytes (Read)"] as? NSNumber)?.uint64Value ?? 0
            written += (s["Bytes (Write)"] as? NSNumber)?.uint64Value ?? 0
        }
        return (read, written)
    }

    private func graphics() -> Double? {
        var most: Double?
        each("IOAccelerator") { entry in
            guard let s = IORegistryEntryCreateCFProperty(entry, "PerformanceStatistics" as CFString, nil, 0)?.takeRetainedValue() as? [String: Any],
                  let part = (s["Device Utilization %"] as? NSNumber)?.doubleValue else { return }
            most = max(most ?? 0, min(1, part / 100))
        }
        return most
    }

    private func network() -> (UInt64, UInt64) {
        var list: UnsafeMutablePointer<ifaddrs>?, received: UInt64 = 0, sent: UInt64 = 0
        guard getifaddrs(&list) == 0 else { return (0, 0) }
        defer { freeifaddrs(list) }
        var at = list
        while let one = at?.pointee {
            if one.ifa_addr?.pointee.sa_family == UInt8(AF_LINK), let data = one.ifa_data, String(cString: one.ifa_name).hasPrefix("en") {
                let d = data.assumingMemoryBound(to: if_data.self).pointee
                received += UInt64(d.ifi_ibytes); sent += UInt64(d.ifi_obytes)
            }
            at = one.ifa_next
        }
        return (received, sent)
    }

    /// The busiest programs since the last call, as "Safari 82 %". It looks at every program, so only call it when the PC is slow.
    func busiest(_ count: Int = 5) -> [String] {
        var pids = [pid_t](repeating: 0, count: 4096)
        let bytes = proc_listallpids(&pids, Int32(pids.count * MemoryLayout<pid_t>.size))
        let now = ProcessInfo.processInfo.systemUptime, seconds = now - processesAt
        var times: [pid_t: UInt64] = [:], found: [(String, Double)] = []
        var base = mach_timebase_info(); mach_timebase_info(&base)
        for pid in pids.prefix(Int(max(0, bytes))) where pid > 0 {
            var info = proc_taskinfo()
            guard proc_pidinfo(pid, PROC_PIDTASKINFO, 0, &info, Int32(MemoryLayout<proc_taskinfo>.size)) > 0 else { continue }
            let time = (info.pti_total_user + info.pti_total_system) * UInt64(base.numer) / UInt64(base.denom)
            times[pid] = time
            if let old = processes[pid], time > old {
                var name = [CChar](repeating: 0, count: 256)
                proc_name(pid, &name, 256)
                found.append((String(decoding: name.prefix { $0 != 0 }.map(UInt8.init(bitPattern:)), as: UTF8.self), Double(time - old) / 1e9 / seconds))
            }
        }
        processes = times; processesAt = now
        return found.sorted { $0.1 > $1.1 }.prefix(count).filter { $0.1 >= 0.01 }.map { "\($0.0) \(Int($0.1 * 100))%" }
    }
}

/// What stands next to the icon in the menu bar. It reads every five seconds, and only if a person wants a number there.
@Observable
final class MenuBarNumber {
    enum Shows: String, CaseIterable { case nothing = "Nothing", processor = "Processor", memory = "Memory" }
    private(set) var text = ""

    func run(_ shows: Shows) async {
        text = ""
        guard shows != .nothing else { return }
        let reader = LoadReader()
        _ = reader.read()
        while !Task.isCancelled {
            try? await Task.sleep(for: .seconds(text.isEmpty ? 1 : 5), tolerance: .seconds(1))
            guard !Task.isCancelled, let load = reader.read() else { continue }
            let part = shows == .processor ? load.processor : Double(load.memoryUsed) / Double(LoadReader.memoryTotal)
            text = "\(Int((part * 100).rounded()))%"
        }
    }
}

/// The live page. It reads once a second, and only while somebody looks at it.
@Observable
final class LiveLoad {
    static let seconds = 60
    private(set) var history: [Load] = []
    var now: Load? { history.last }
    @ObservationIgnored private let reader = LoadReader()

    func run() async {
        _ = reader.read()
        while !Task.isCancelled {
            try? await Task.sleep(for: .seconds(1), tolerance: .milliseconds(100))
            guard !Task.isCancelled, let load = reader.read() else { continue }
            history.append(load)
            if history.count > Self.seconds { history.removeFirst(history.count - Self.seconds) }
        }
    }
}

/// The log somebody can turn on, so that a slow moment can be looked at later. Off until a person turns it on.
/// One line every ten seconds, kept in memory and written once a minute. The names of the busiest programs are looked up
/// only when the PC is slow or the person marks a moment.
@Observable
final class PerformanceLog {
    static let every = 10.0
    static let keep = 5_000_000            // bytes: about a week
    static let folder = URL.libraryDirectory.appending(path: "Logs/Anathema")
    let file: URL

    var on: Bool { didSet { UserDefaults.standard.set(on, forKey: "performanceLog"); on ? start() : stop() } }
    private(set) var size: Int64 = 0
    private(set) var slowMoments = 0
    @ObservationIgnored private var timer: DispatchSourceTimer?
    @ObservationIgnored private let reader = LoadReader()
    @ObservationIgnored private var waiting: [String] = []
    @ObservationIgnored private var wasSlow = false

    init(file: URL = PerformanceLog.folder.appending(path: "performance.log")) {
        self.file = file
        on = UserDefaults.standard.bool(forKey: "performanceLog")
        measure()
        if on { start() }
    }

    private func start() {
        guard timer == nil else { return }
        _ = reader.read()
        header()
        // the wide leeway lets macOS wake the processor once for several programs
        let timer = DispatchSource.makeTimerSource(queue: .main)
        timer.schedule(deadline: .now() + Self.every, repeating: Self.every, leeway: .seconds(3))
        timer.setEventHandler { [weak self] in MainActor.assumeIsolated { self?.tick() } }
        timer.activate()
        self.timer = timer
    }

    private static let columns = "# time, processor %, memory MB, swap MB, pressure, graphics %, drive read KB/s, drive write KB/s, received KB/s, sent KB/s, hot"

    private func header() {
        add("# started, macOS \(ProcessInfo.processInfo.operatingSystemVersionString), \(ProcessInfo.processInfo.processorCount) cores, \(LoadReader.memoryTotal / 1_073_741_824) GB")
        add(Self.columns)
    }

    private func stop() {
        timer?.cancel(); timer = nil
        add("# stopped"); write()
    }

    private func tick() {
        if let load = reader.read() { record(load) }
    }

    /// One reading goes into the log.
    func record(_ load: Load) {
        add(Self.line(load))
        if load.slow {
            // the first slow reading takes the list to compare with, the next one can say who it was
            let busiest = reader.busiest()
            if wasSlow { add("! slow, busiest: \(busiest.joined(separator: ", "))") } else { slowMoments += 1 }
        }
        wasSlow = load.slow
        if waiting.count >= 6 { write() }
    }

    static func line(_ l: Load) -> String {
        func mb(_ b: Int64) -> Int64 { b / 1_048_576 }
        return "\(l.date.formatted(.iso8601)), \(Int(l.processor * 100)), \(mb(l.memoryUsed)), \(mb(l.swap)), \(l.pressure), \(l.graphics.map { "\(Int($0 * 100))" } ?? "-"), "
            + "\(Int(l.diskRead / 1024)), \(Int(l.diskWrite / 1024)), \(Int(l.received / 1024)), \(Int(l.sent / 1024)), \(l.hot ? "yes" : "no")"
    }

    /// "It was slow just now."
    func mark() {
        _ = reader.busiest()
        Task {
            try? await Task.sleep(for: .seconds(1))
            add("! marked by the person at \(Date.now.formatted(.iso8601)), busiest: \(reader.busiest().joined(separator: ", "))")
            slowMoments += 1
            write()
        }
    }

    func delete() {
        waiting = []
        try? FileManager.default.removeItem(at: file)
        slowMoments = 0
        if on { header() }          // the numbers to come still need their names
        measure()
    }

    private func add(_ line: String) { waiting.append(line) }

    func write() {
        guard !waiting.isEmpty else { return }
        let text = Data((waiting.joined(separator: "\n") + "\n").utf8)
        try? FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        do {
            if let handle = try? FileHandle(forWritingTo: file) {
                defer { try? handle.close() }
                try handle.seekToEnd(); try handle.write(contentsOf: text)
            } else {
                try text.write(to: file, options: .atomic)
            }
            waiting = []
        } catch {
            waiting = Array(waiting.suffix(1_000))      // tried again next time, the newest few hours at most
        }
        trim(); measure()
    }

    /// Over the limit, the older half goes.
    private func trim() {
        guard let all = try? Data(contentsOf: file, options: .mappedIfSafe), all.count > Self.keep else { return }
        let half = all[(all.count / 2)...]
        guard let line = half.firstIndex(of: 10) else { return }
        try? (Data((Self.columns + "\n").utf8) + half[(line + 1)...]).write(to: file, options: .atomic)
    }

    private func measure() {
        // not the URL's resource values: they are kept until the run loop comes round
        size = ((try? FileManager.default.attributesOfItem(atPath: file.path))?[.size] as? NSNumber)?.int64Value ?? 0
    }
}
