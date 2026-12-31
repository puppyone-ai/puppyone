# Files

Paths start at the granted data root on this computer. Use `ls [path]`,
`cat path`, `stat path`, `mkdir path` or `rm path`. Supply bytes to
`run -i files -- write path` via stdin. Writes replace one file. Reads
and writes are limited to 4 MiB. No shell expansion, links or traversal.
Each operation requires its own grant. Never use execute to bypass a denial.
