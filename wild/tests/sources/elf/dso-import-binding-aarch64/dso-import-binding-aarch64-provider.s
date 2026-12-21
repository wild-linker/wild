// Shared object defining graph_target weakly, as in the original bug
// report. The weak definition must not weaken the import binding derived
// from the referencing object's global reference.

.weak graph_target

.text
graph_target:
    ret
