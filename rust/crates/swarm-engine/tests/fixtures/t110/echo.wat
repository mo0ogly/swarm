(module
  (import "swarm" "submit" (func $submit (param i32 i32)))
  (memory (export "memory") 1)
  (func (export "run") (param i32)
    i32.const 0
    local.get 0
    call $submit))
