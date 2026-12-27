use bsl_abi::{AotBinaryOp, AotUnaryOp};
use bsl_syntax::{BinaryOp, UnaryOp};

fn syntax_unary(op: AotUnaryOp) -> UnaryOp {
    match op {
        AotUnaryOp::Plus => UnaryOp::Plus,
        AotUnaryOp::Minus => UnaryOp::Minus,
        AotUnaryOp::Not => UnaryOp::Not,
    }
}

fn abi_unary(op: UnaryOp) -> AotUnaryOp {
    match op {
        UnaryOp::Plus => AotUnaryOp::Plus,
        UnaryOp::Minus => AotUnaryOp::Minus,
        UnaryOp::Not => AotUnaryOp::Not,
    }
}

fn syntax_binary(op: AotBinaryOp) -> BinaryOp {
    match op {
        AotBinaryOp::Add => BinaryOp::Add,
        AotBinaryOp::Sub => BinaryOp::Sub,
        AotBinaryOp::Mul => BinaryOp::Mul,
        AotBinaryOp::Div => BinaryOp::Div,
        AotBinaryOp::Mod => BinaryOp::Mod,
        AotBinaryOp::Eq => BinaryOp::Eq,
        AotBinaryOp::NotEq => BinaryOp::NotEq,
        AotBinaryOp::Lt => BinaryOp::Lt,
        AotBinaryOp::Le => BinaryOp::Le,
        AotBinaryOp::Gt => BinaryOp::Gt,
        AotBinaryOp::Ge => BinaryOp::Ge,
        AotBinaryOp::And => BinaryOp::And,
        AotBinaryOp::Or => BinaryOp::Or,
    }
}

fn abi_binary(op: BinaryOp) -> AotBinaryOp {
    match op {
        BinaryOp::Add => AotBinaryOp::Add,
        BinaryOp::Sub => AotBinaryOp::Sub,
        BinaryOp::Mul => AotBinaryOp::Mul,
        BinaryOp::Div => AotBinaryOp::Div,
        BinaryOp::Mod => AotBinaryOp::Mod,
        BinaryOp::Eq => AotBinaryOp::Eq,
        BinaryOp::NotEq => AotBinaryOp::NotEq,
        BinaryOp::Lt => AotBinaryOp::Lt,
        BinaryOp::Le => AotBinaryOp::Le,
        BinaryOp::Gt => AotBinaryOp::Gt,
        BinaryOp::Ge => AotBinaryOp::Ge,
        BinaryOp::And => AotBinaryOp::And,
        BinaryOp::Or => AotBinaryOp::Or,
    }
}

#[test]
fn aot_unary_op_matches_syntax_order_and_mapping() {
    let cases = [
        (UnaryOp::Plus, AotUnaryOp::Plus),
        (UnaryOp::Minus, AotUnaryOp::Minus),
        (UnaryOp::Not, AotUnaryOp::Not),
    ];
    for (syntax, abi) in cases {
        assert_eq!(syntax as u32, abi as u32);
        assert_eq!(abi_unary(syntax), abi);
        assert_eq!(syntax_unary(abi), syntax);
    }
}

#[test]
fn aot_binary_op_matches_syntax_order_and_mapping() {
    let cases = [
        (BinaryOp::Add, AotBinaryOp::Add),
        (BinaryOp::Sub, AotBinaryOp::Sub),
        (BinaryOp::Mul, AotBinaryOp::Mul),
        (BinaryOp::Div, AotBinaryOp::Div),
        (BinaryOp::Mod, AotBinaryOp::Mod),
        (BinaryOp::Eq, AotBinaryOp::Eq),
        (BinaryOp::NotEq, AotBinaryOp::NotEq),
        (BinaryOp::Lt, AotBinaryOp::Lt),
        (BinaryOp::Le, AotBinaryOp::Le),
        (BinaryOp::Gt, AotBinaryOp::Gt),
        (BinaryOp::Ge, AotBinaryOp::Ge),
        (BinaryOp::And, AotBinaryOp::And),
        (BinaryOp::Or, AotBinaryOp::Or),
    ];
    for (syntax, abi) in cases {
        assert_eq!(syntax as u32, abi as u32);
        assert_eq!(abi_binary(syntax), abi);
        assert_eq!(syntax_binary(abi), syntax);
    }
}
