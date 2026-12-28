import Foundation
import Testing

/// Waits for the model's own tasks, which run on the main actor beside the test.
func until(_ what: String, seconds: Double = 20, _ done: () -> Bool) async {
    let end = Date.now.addingTimeInterval(seconds)
    while !done(), Date.now < end { try? await Task.sleep(for: .milliseconds(20)) }
    #expect(done(), "never happened: \(what)")
}

func component(_ demo: Demo, _ name: String) -> Component { demo.components.first { $0.name == name }! }
