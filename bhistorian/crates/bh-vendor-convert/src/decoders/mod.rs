//! 格式族解码器。每个解码器只声明「认什么格式」，不声明「支持什么机型」。
//! 新增格式族 = 在 [`crate::registry`] 注册一个 [`crate::registry::Decoder`]。

pub mod xiaomi_board;
pub mod xiaomi_greezer;
pub mod xiaomi_mca;
pub mod xiaomi_smartpower;
pub mod xiaomi_thermal_csv;

/// 字节内容 → 文本（UTF-8 无损转换；无效字节替换），调用方再按 `\n` 分行并剥掉行尾 `\r`
/// （`adb shell` 输出为 CRLF，`adb pull` 的文件为 LF，05 A.1）。
pub(crate) fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// 逐行迭代（已剥行尾 `\r`），带 1 起始行号。
pub(crate) fn numbered_lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.split('\n')
        .map(|l| l.trim_end_matches('\r'))
        .enumerate()
}
