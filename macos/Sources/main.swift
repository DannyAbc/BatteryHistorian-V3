// Copyright 2026 CXL
// SPDX-License-Identifier: Apache-2.0
import AppKit

let application = NSApplication.shared
let delegate = AppDelegate()
application.delegate = delegate
application.setActivationPolicy(.regular)
application.run()
