SECTIONS {
    .bar : {
        *(.data.foo)
        *(.data.baz)
    }
    alias_primary = target_primary;
    alias_secondary = target_secondary;
    alias_chain = alias_secondary;
    PROVIDE(alias_provide = target_secondary);
}
