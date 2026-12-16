macro_rules! ids {
    ($($(#[$attribute:meta])* $name:ident),* $(,)?) => {$(
        $(#[$attribute])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub u32);

        impl $name {
            pub fn index(self) -> usize {
                self.0 as usize
            }
        }
    )*};
}

ids! {
    ImageId,
    TypeId,
    MethodId,
    TypeRefId,
    GenericClassId,
    GenericInstanceId,
    GenericParameterId,
    ArrayTypeId,
    MethodSpecId,
}
