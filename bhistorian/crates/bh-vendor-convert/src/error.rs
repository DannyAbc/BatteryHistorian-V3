/// 转换器错误：带退出码的单行消息（stderr 直接输出）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConvertError {
    /// 进程退出码（见 [`crate::exit_code`]）。
    pub code: i32,
    /// 人可读消息（不含任何设备标识值）。
    pub message: String,
}

impl ConvertError {
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn usage(message: impl Into<String>) -> Self {
        Self::new(crate::exit_code::USAGE, message)
    }

    pub fn undecodable(message: impl Into<String>) -> Self {
        Self::new(crate::exit_code::UNDECODABLE, message)
    }

    pub fn self_check(message: impl Into<String>) -> Self {
        Self::new(crate::exit_code::SELF_CHECK, message)
    }
}

impl std::fmt::Display for ConvertError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for ConvertError {}

impl From<std::io::Error> for ConvertError {
    fn from(e: std::io::Error) -> Self {
        Self::usage(format!("I/O 错误: {e}"))
    }
}
