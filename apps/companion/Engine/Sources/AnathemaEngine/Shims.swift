import Foundation

/// SystemInfo.swift formats a date with this, which lives in one of the old app's screens.
enum UpdateText {
    static func day(_ date: Date, locale: Locale = .current) -> String {
        date.formatted(.dateTime.day().month().year().locale(locale))
    }
}
