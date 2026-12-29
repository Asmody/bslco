use bsl_runtime::value::{ObjId as PathObjId, Value as PathValue, ValueTag as PathValueTag};
use bsl_runtime::{ObjId, Value, ValueTag};

#[test]
fn runtime_value_types_are_the_shared_abi_types() {
    // Same type at the compile-time level, both through the crate root and
    // through the pre-existing `bsl_runtime::value` module path.
    let from_root: bsl_abi::Value = Value::int(7);
    let from_path: bsl_abi::Value = PathValue::int(7);
    assert_eq!(from_root, from_path);
    assert_eq!(from_root.tag(), ValueTag::Int);
    let tag: bsl_abi::ValueTag = ValueTag::Int;
    let path_tag: bsl_abi::ValueTag = PathValueTag::Int;
    assert_eq!(tag, path_tag);
    assert_eq!(from_root.tag(), tag);

    let id: bsl_abi::ObjId = ObjId {
        index: 4,
        generation: 2,
    };
    let path_id: bsl_abi::ObjId = PathObjId {
        index: 4,
        generation: 2,
    };
    assert_eq!(id, path_id);
    assert_eq!(Value::obj(id).as_obj(), Some(path_id));
    assert_eq!(std::mem::size_of::<Value>(), 16);
    assert_eq!(std::mem::align_of::<Value>(), 8);
    assert_eq!(
        std::mem::size_of::<Value>(),
        std::mem::size_of::<bsl_abi::Value>()
    );
    assert_eq!(
        std::mem::align_of::<Value>(),
        std::mem::align_of::<bsl_abi::Value>()
    );
}
