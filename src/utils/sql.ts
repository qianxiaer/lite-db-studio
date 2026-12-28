import { format as formatSql } from 'sql-formatter'

export interface SqlStatementSpan {
  sql: string
  from: number
  to: number
}

/**
 * 跳过 SQL 字符串字面量、反引号标识符与注释（-- / # / /* ... *\/），按分号切分语句
 */
export function splitSqlStatements(doc: string): SqlStatementSpan[] {
  const spans: SqlStatementSpan[] = []
  const len = doc.length
  let i = 0
  let start = 0

  while (i < len) {
    const ch = doc[i]
    const next = i + 1 < len ? doc[i + 1] : ''

    // 行注释 -- 或 #
    if ((ch === '-' && next === '-') || ch === '#') {
      while (i < len && doc[i] !== '\n') i++
      continue
    }
    // 块注释 /* ... */
    if (ch === '/' && next === '*') {
      i += 2
      while (i + 1 < len && !(doc[i] === '*' && doc[i + 1] === '/')) i++
      i = Math.min(i + 2, len)
      continue
    }
    // 引号字面量或标识符
    if (ch === "'" || ch === '"' || ch === '`') {
      const quote = ch
      i++
      while (i < len) {
        if (doc[i] === '\\' && quote !== '`' && i + 1 < len) {
          i += 2
          continue
        }
        if (doc[i] === quote) {
          if (i + 1 < len && doc[i + 1] === quote) {
            i += 2
            continue
          }
          i++
          break
        }
        i++
      }
      continue
    }

    if (ch === ';') {
      const raw = doc.slice(start, i)
      const trimmed = raw.trim()
      if (trimmed) {
        spans.push({ sql: trimmed, from: start, to: i })
      }
      i++
      start = i
      continue
    }
    i++
  }

  if (start < len) {
    const raw = doc.slice(start)
    const trimmed = raw.trim()
    if (trimmed) {
      spans.push({ sql: trimmed, from: start, to: len })
    }
  }
  return spans
}

/**
 * 提取光标所在位置的单条 SQL 语句；若光标位于末尾空白或最后分号之后，取最后一条有效语句
 */
export function extractSqlStatementAtCursor(doc: string, cursorOffset: number): string {
  const spans = splitSqlStatements(doc)
  if (spans.length === 0) return ''
  for (const s of spans) {
    if (cursorOffset >= s.from && cursorOffset <= s.to) {
      return s.sql
    }
  }
  // 光标在最后一个分号之后或语句间空白处：优先取紧邻的前一条
  let prev = spans[0]
  for (const s of spans) {
    if (s.from <= cursorOffset) {
      prev = s
    } else {
      break
    }
  }
  return prev.sql
}

export function quoteSqlIdent(ident: string): string {
  return `\`${ident.replace(/`/g, '``')}\``
}

export function toSqlLiteral(val: unknown): string {
  if (val === null || val === undefined) return 'NULL'
  if (typeof val === 'number') return String(val)
  if (typeof val === 'boolean') return val ? '1' : '0'
  const s = String(val).replace(/\\/g, '\\\\').replace(/'/g, "\\'")
  return `'${s}'`
}

export function buildInsertSql(
  tableRef: string,
  columns: string[],
  row: unknown[],
): string {
  const colList = columns.map(quoteSqlIdent).join(', ')
  const valList = row.map(toSqlLiteral).join(', ')
  return `INSERT INTO ${tableRef} (${colList}) VALUES (${valList});`
}

/**
 * 跳过引号/反引号切分 MySQL SHOW CREATE VIEW 的头部与主体 SELECT 语句
 */
function splitMysqlViewHeaderAndBody(rawDdl: string): { header: string; body: string } | null {
  const upper = rawDdl.toUpperCase()
  const len = rawDdl.length
  let i = 0

  const skipQuoted = (idx: number): number => {
    const q = rawDdl[idx]
    let p = idx + 1
    while (p < len) {
      if (rawDdl[p] === '\\' && q !== '`' && p + 1 < len) {
        p += 2
        continue
      }
      if (rawDdl[p] === q) {
        if (p + 1 < len && rawDdl[p + 1] === q) {
          p += 2
          continue
        }
        return p + 1
      }
      p++
    }
    return len
  }

  let foundView = false
  while (i < len) {
    const ch = rawDdl[i]
    if (ch === "'" || ch === '"' || ch === '`') {
      i = skipQuoted(i)
      continue
    }
    if (!foundView && upper.startsWith('VIEW', i)) {
      const prevOk = i === 0 || /\s/.test(rawDdl[i - 1])
      const nextOk = i + 4 < len && /\s/.test(rawDdl[i + 4])
      if (prevOk && nextOk) {
        foundView = true
        i += 4
        continue
      }
    }
    if (foundView && upper.startsWith('AS', i)) {
      const prevOk = i > 0 && /\s/.test(rawDdl[i - 1])
      const nextOk = i + 2 < len && /\s/.test(rawDdl[i + 2])
      if (prevOk && nextOk) {
        const header = rawDdl.slice(0, i + 2).trim()
        const body = rawDdl.slice(i + 2).trim()
        if (body) return { header, body }
        return null
      }
    }
    i++
  }
  return null
}

function fallbackFormatViewClause(sql: string): string {
  const keywords = [
    'UNION ALL',
    'UNION',
    'LEFT OUTER JOIN',
    'RIGHT OUTER JOIN',
    'LEFT JOIN',
    'RIGHT JOIN',
    'INNER JOIN',
    'CROSS JOIN',
    'JOIN',
    'GROUP BY',
    'ORDER BY',
    'HAVING',
    'WHERE',
    'LIMIT',
    'FROM',
    'SELECT',
  ]
  const upper = sql.toUpperCase()
  const len = sql.length
  let out = ''
  let i = 0

  while (i < len) {
    const ch = sql[i]
    if (ch === "'" || ch === '"' || ch === '`') {
      const start = i
      const q = ch
      i++
      while (i < len) {
        if (sql[i] === '\\' && q !== '`' && i + 1 < len) {
          i += 2
          continue
        }
        if (sql[i] === q) {
          if (i + 1 < len && sql[i + 1] === q) {
            i += 2
            continue
          }
          i++
          break
        }
        i++
      }
      out += sql.slice(start, i)
      continue
    }

    let matchedKw: string | null = null
    if (i === 0 || /[\s(]/.test(sql[i - 1])) {
      for (const kw of keywords) {
        if (upper.startsWith(kw, i)) {
          const endIdx = i + kw.length
          if (endIdx < len && /[\s(]/.test(sql[endIdx])) {
            matchedKw = kw
            break
          }
        }
      }
    }

    if (matchedKw) {
      if (out.length > 0 && !out.endsWith('\n')) {
        out = out.replace(/[ \t]+$/, '') + '\n'
      }
      out += matchedKw
      i += matchedKw.length
      continue
    }

    out += ch
    i++
  }

  return out.trim()
}

/**
 * 格式化 MySQL SHOW CREATE VIEW 语句，提升长视图可读性
 */
export function formatMysqlViewDdl(rawDdl: string): string {
  const trimmed = rawDdl.trim()
  if (!trimmed) return rawDdl

  const split = splitMysqlViewHeaderAndBody(trimmed)
  if (split) {
    try {
      const formattedBody = formatSql(split.body, {
        language: 'mysql',
        keywordCase: 'upper',
        tabWidth: 2,
      })
      return `${split.header}\n${formattedBody}`
    } catch {
      return `${split.header}\n${fallbackFormatViewClause(split.body)}`
    }
  }

  try {
    return formatSql(trimmed, {
      language: 'mysql',
      keywordCase: 'upper',
      tabWidth: 2,
    })
  } catch {
    return fallbackFormatViewClause(trimmed)
  }
}

