import Carbon.HIToolbox
import LauncherFFI

/// Carbon's virtual key codes, each the key's position on a US layout.
private let keyCodes: [Key: Int] = {
    var codes: [Key: Int] = [
        .left: kVK_LeftArrow, .right: kVK_RightArrow, .up: kVK_UpArrow, .down: kVK_DownArrow,
        .return: kVK_Return, .delete: kVK_Delete, .space: kVK_Space,
    ]
    let characters: [String: Int] = [
        "a": kVK_ANSI_A, "b": kVK_ANSI_B, "c": kVK_ANSI_C, "d": kVK_ANSI_D, "e": kVK_ANSI_E, "f": kVK_ANSI_F,
        "g": kVK_ANSI_G, "h": kVK_ANSI_H, "i": kVK_ANSI_I, "j": kVK_ANSI_J, "k": kVK_ANSI_K, "l": kVK_ANSI_L,
        "m": kVK_ANSI_M, "n": kVK_ANSI_N, "o": kVK_ANSI_O, "p": kVK_ANSI_P, "q": kVK_ANSI_Q, "r": kVK_ANSI_R,
        "s": kVK_ANSI_S, "t": kVK_ANSI_T, "u": kVK_ANSI_U, "v": kVK_ANSI_V, "w": kVK_ANSI_W, "x": kVK_ANSI_X,
        "y": kVK_ANSI_Y, "z": kVK_ANSI_Z, "0": kVK_ANSI_0, "1": kVK_ANSI_1, "2": kVK_ANSI_2, "3": kVK_ANSI_3,
        "4": kVK_ANSI_4, "5": kVK_ANSI_5, "6": kVK_ANSI_6, "7": kVK_ANSI_7, "8": kVK_ANSI_8, "9": kVK_ANSI_9,
    ]
    for (character, code) in characters {
        codes[.character(character: character)] = code
    }
    return codes
}()

extension Key {
    /// The key at Carbon's virtual key code; `nil` for one a hotkey can't use.
    public init?(keyCode: Int) {
        guard let key = keyCodes.first(where: { $0.value == keyCode })?.key else { return nil }
        self = key
    }
}

extension Hotkey {
    /// Carbon's virtual key code: the key's position on a US layout.
    public var keyCode: Int? {
        keyCodes[key]
    }

    public var carbonModifiers: Int {
        (control ? controlKey : 0) | (option ? optionKey : 0) | (shift ? shiftKey : 0) | (command ? cmdKey : 0)
    }
}
