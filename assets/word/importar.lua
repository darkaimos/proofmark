-- Deja lo que sale de un documento de Word como lo escribiría una persona en LaTeX.

local stringify = pandoc.utils.stringify

-- Los marcadores de Word a los que apunta algo, y a qué figura, tabla o título corresponden.
local used, alias = {}, {}

-- El texto, con los espacios duros como espacios corrientes: siguen siendo un carácter.
local function plain_text(el)
  return (stringify(el):gsub('\u{a0}', ' '))
end

-- El marcador suele estar dentro del título, alrededor de «Figura 1».
local function own_id(el, inside)
  pandoc.Div(inside):walk({ Span = function(span)
    if used[span.identifier] then
      if el.identifier == '' then el.identifier = span.identifier end
      alias[span.identifier] = el.identifier
    end
  end })
  if el.identifier ~= '' then alias[el.identifier] = el.identifier end
end

-- Signos que las letras de LaTeX no traen, o solo en las fórmulas.
local SIGNS = {
  ['→'] = '\\rightarrow', ['←'] = '\\leftarrow', ['↔'] = '\\leftrightarrow', ['↑'] = '\\uparrow', ['↓'] = '\\downarrow',
  ['⇒'] = '\\Rightarrow', ['⇐'] = '\\Leftarrow', ['⇔'] = '\\Leftrightarrow',
  ['≤'] = '\\leq', ['≥'] = '\\geq', ['≠'] = '\\neq', ['≈'] = '\\approx', ['≡'] = '\\equiv', ['∞'] = '\\infty',
  ['∈'] = '\\in', ['∉'] = '\\notin', ['⊂'] = '\\subset', ['∪'] = '\\cup', ['∩'] = '\\cap', ['∅'] = '\\emptyset',
  ['∀'] = '\\forall', ['∃'] = '\\exists', ['∑'] = '\\sum', ['∏'] = '\\prod', ['∫'] = '\\int', ['√'] = '\\surd',
  ['∂'] = '\\partial', ['∇'] = '\\nabla', ['−'] = '-', ['∙'] = '\\cdot', ['⋅'] = '\\cdot', ['✓'] = '\\checkmark', ['✔'] = '\\checkmark',
  ['☑'] = '\\checkmark', ['✗'] = '\\times', ['✘'] = '\\times', ['◻'] = '\\square', ['□'] = '\\square', ['☐'] = '\\square',
  ['■'] = '\\blacksquare', ['▪'] = '\\blacksquare', ['●'] = '\\bullet', ['○'] = '\\circ', ['★'] = '\\bigstar', ['∼'] = '\\sim', ['∝'] = '\\propto',
  ['α'] = '\\alpha', ['β'] = '\\beta', ['γ'] = '\\gamma', ['δ'] = '\\delta', ['ε'] = '\\varepsilon', ['ζ'] = '\\zeta',
  ['η'] = '\\eta', ['θ'] = '\\theta', ['ι'] = '\\iota', ['κ'] = '\\kappa', ['λ'] = '\\lambda', ['μ'] = '\\mu',
  ['ν'] = '\\nu', ['ξ'] = '\\xi', ['π'] = '\\pi', ['ρ'] = '\\rho', ['σ'] = '\\sigma', ['ς'] = '\\varsigma', ['τ'] = '\\tau',
  ['υ'] = '\\upsilon', ['φ'] = '\\varphi', ['χ'] = '\\chi', ['ψ'] = '\\psi', ['ω'] = '\\omega',
  ['Γ'] = '\\Gamma', ['Δ'] = '\\Delta', ['Θ'] = '\\Theta', ['Λ'] = '\\Lambda', ['Ξ'] = '\\Xi', ['Π'] = '\\Pi',
  ['Σ'] = '\\Sigma', ['Φ'] = '\\Phi', ['Ψ'] = '\\Psi', ['Ω'] = '\\Omega',
}

local function signs(el)
  local out, plain, found = pandoc.List(), '', false
  for _, code in utf8.codes(el.text) do
    local char = utf8.char(code)
    if code >= 0xE000 and code <= 0xF8FF then
      -- Símbolos de las letras Wingdings y parecidas: fuera de Word no son nada.
      found = true
    elseif SIGNS[char] then
      found = true
      if plain ~= '' then out:insert(pandoc.Str(plain)) plain = '' end
      out:insert(pandoc.Math('InlineMath', SIGNS[char]))
    else
      plain = plain .. char
    end
  end
  if not found then return nil end
  if plain ~= '' then out:insert(pandoc.Str(plain)) end
  return out
end

-- «Figura 1. Una foto» -> «Una foto»: el número lo pone LaTeX.
local WORDS = { 'figura', 'figure', 'fig%.?', 'tabla', 'table', 'cuadro', 'ilustración', 'illustration', 'imagen', 'image', 'gráfico', 'chart' }

-- Quita del principio tantas letras como `count`, sin perder el formato de lo demás.
local function drop(inlines, count)
  local out = pandoc.List()
  for _, el in ipairs(inlines) do
    if count <= 0 then
      out:insert(el)
    elseif el.t == 'Str' then
      local size = utf8.len(el.text)
      if size > count then
        out:insert(pandoc.Str(el.text:sub(utf8.offset(el.text, count + 1))))
        count = 0
      else
        count = count - size
      end
    elseif el.t == 'Space' or el.t == 'SoftBreak' or el.t == 'LineBreak' then
      count = count - 1
    elseif el.content then
      local size = utf8.len(stringify(el))
      if size > count then
        el.content = drop(el.content, count)
        out:insert(el)
      end
      count = count - size
    else
      out:insert(el)
    end
  end
  while out[1] and out[1].t == 'Space' do out:remove(1) end
  return out
end

local function without_number(blocks)
  local first = blocks[1]
  if not first or not first.content then return blocks end
  local text = plain_text(first.content)
  local lower = pandoc.text.lower(text)
  for _, word in ipairs(WORDS) do
    local start = lower:match('^(' .. word .. '%s+%d[%d%.%-]*%s*[%.:%)]?%s*[—–-]?%s*)')
    if start and #start < #text then
      first.content = drop(first.content, utf8.len(start))
      return blocks
    end
  end
  return blocks
end

local function is_caption(block)
  if not block or (block.t ~= 'Para' and block.t ~= 'Plain') then return false end
  local lower = pandoc.text.lower(plain_text(block))
  if #lower > 300 then return false end
  for _, word in ipairs(WORDS) do
    if lower:match('^' .. word .. '%s+%d[%d%.%-]*%s*[%.:%)—–-]') then return true end
  end
  return false
end

local function lone_image(block)
  if not block or (block.t ~= 'Para' and block.t ~= 'Plain') then return nil end
  local image
  for _, el in ipairs(block.content) do
    if el.t == 'Image' and not image then image = el
    elseif el.t ~= 'Space' and el.t ~= 'SoftBreak' and el.t ~= 'LineBreak' then return nil end
  end
  return image
end

-- Word mide las imágenes en pulgadas; mejor una parte del ancho del texto, que mide 6,3.
local function image_size(img)
  local inches = tonumber((img.attributes.width or ''):match('^([%d%.]+)in$'))
  img.attributes.height = nil
  img.attributes.width = inches and string.format('%d%%', math.max(3, math.min(100, math.floor(inches / 6.3 * 100 + 0.5)))) or nil
  img.title = ''
  return img
end

-- Cada imagen, sola y con título si lo tiene debajo o encima.
local function figures(blocks)
  local out, i = pandoc.List(), 1
  while i <= #blocks do
    local block = blocks[i]
    local image = lone_image(block)
    if image then
      image.caption = {}
      local caption
      local fig = pandoc.Figure({ pandoc.Plain({ image }) }, {})
      if is_caption(blocks[i + 1]) then
        own_id(fig, { blocks[i + 1] })
        caption = without_number(pandoc.List({ pandoc.Plain(blocks[i + 1].content) }))
        i = i + 1
      end
      fig.caption = { long = caption or {} }
      out:insert(fig)
    elseif is_caption(block) and blocks[i + 1] and blocks[i + 1].t == 'Table' and #blocks[i + 1].caption.long == 0 then
      local tab = blocks[i + 1]
      own_id(tab, { block })
      tab.caption = { long = without_number(pandoc.List({ pandoc.Plain(block.content) })) }
      out:insert(tab)
      i = i + 1
    elseif block.t == 'Table' and #block.caption.long == 0 and is_caption(blocks[i + 1]) then
      own_id(block, { blocks[i + 1] })
      block.caption = { long = without_number(pandoc.List({ pandoc.Plain(blocks[i + 1].content) })) }
      out:insert(block)
      i = i + 1
    else
      out:insert(block)
    end
    i = i + 1
  end
  return out
end

local function latex(inlines)
  local text = pandoc.write(pandoc.Pandoc({ pandoc.Plain(inlines) }), 'latex')
  return (text:gsub('%s*\n%s*', ' '):gsub('^%s+', ''):gsub('%s+$', ''))
end

-- Las tablas corrientes, con `tabular`: se leen bien y se pueden editar como una hoja de cálculo.
local function simple_table(tab)
  local rows = pandoc.List()
  for _, row in ipairs(tab.head.rows) do rows:insert(row) end
  local heads = #rows
  for _, body in ipairs(tab.bodies) do
    for _, row in ipairs(body.head) do rows:insert(row) end
    for _, row in ipairs(body.body) do rows:insert(row) end
  end
  for _, row in ipairs(tab.foot.rows) do rows:insert(row) end
  if #rows == 0 or #rows > 35 then return nil end
  -- Sin cabecera marcada: casi siempre es la primera fila.
  if heads == 0 and #rows > 1 then heads = 1 end

  local widths, lines = {}, {}
  for r, row in ipairs(rows) do
    if #row.cells ~= #tab.colspecs then return nil end
    local cells = {}
    for c, cell in ipairs(row.cells) do
      if cell.row_span ~= 1 or cell.col_span ~= 1 or #cell.contents > 1 then return nil end
      local block = cell.contents[1]
      if block and block.t ~= 'Plain' and block.t ~= 'Para' then return nil end
      local content = block and block.content or {}
      local bad = false
      pandoc.Plain(content):walk({ Image = function() bad = true end, Note = function() bad = true end, LineBreak = function() bad = true end })
      if bad then return nil end
      widths[c] = math.max(widths[c] or 0, utf8.len(stringify(content)) or 0)
      -- La cabecera de Word suele ir en negrita.
      if r <= heads and #content == 1 and content[1].t == 'Strong' then content = content[1].content end
      local text = latex(content)
      -- Un corchete al principio de la fila se tomaría por la opción de `\\`.
      if c == 1 and text:match('^%[') then text = '{}' .. text end
      cells[c] = text
    end
    lines[r] = '    ' .. table.concat(cells, ' & ') .. ' \\\\'
  end
  local total = 0
  for _, width in ipairs(widths) do total = total + width + 2 end
  if total > 92 then return nil end

  local columns = ''
  for c, spec in ipairs(tab.colspecs) do
    local align = spec[1]
    for _, row in ipairs(rows) do
      if row.cells[c].contents[1] and align == 'AlignDefault' then align = row.cells[c].alignment end
    end
    columns = columns .. (align == 'AlignRight' and 'r' or align == 'AlignCenter' and 'c' or 'l')
  end
  local out = { '\\begin{table}[htbp]', '  \\centering' }
  local caption = tab.caption.long[1] and latex(tab.caption.long[1].content or {}) or ''
  if caption ~= '' then table.insert(out, '  \\caption{' .. caption .. '}') end
  if tab.identifier ~= '' then table.insert(out, '  \\label{' .. tab.identifier .. '}') end
  table.insert(out, '  \\begin{tabular}{' .. columns .. '}')
  table.insert(out, '    \\toprule')
  for r, line in ipairs(lines) do
    table.insert(out, line)
    if r == heads and r < #lines then table.insert(out, '    \\midrule') end
  end
  table.insert(out, '    \\bottomrule')
  table.insert(out, '  \\end{tabular}')
  table.insert(out, '\\end{table}')
  return pandoc.RawBlock('latex', table.concat(out, '\n'))
end

function Pandoc(doc)
  doc:walk({ Link = function(link) if link.target:match('^#') then used[link.target:sub(2)] = true end end })
  -- Primero lo que viene del control de cambios: lo borrado fuera, y los comentarios como notas.
  doc = doc:walk({
    Span = function(span)
      local class = span.classes[1]
      if class == 'deletion' or class == 'comment-end' or class == 'paragraph-deletion' then return {} end
      if class == 'insertion' then return span.content end
      if class == 'comment-start' then
        local text = stringify(span.content):gsub('%s+', ' ')
        return text == '' and {} or pandoc.RawInline('latex', '% TODO: ' .. text .. '\n')
      end
      if class == 'mark' then return span.content end
      -- Marcadores que Word pone por su cuenta.
      if span.identifier ~= '' and #span.content == 0 and not used[span.identifier] then return {} end
    end,
  })

  -- El índice de Word es texto normal: se cambia por el de verdad.
  local toc, blocks = false, pandoc.List()
  for _, block in ipairs(doc.blocks) do
    local style = block.t == 'Div' and (block.attributes['custom-style'] or '') or ''
    if style:match('^[Tt][Oo][Cc]') then
      local last = blocks[#blocks]
      local title = last and #blocks > 0 and pandoc.text.lower(plain_text(last)) or ''
      if not toc and (title:match('^índice') or title:match('^contenido') or title:match('^contents') or title:match('^table of contents') or title:match('^tabla de contenido')) then
        blocks:remove(#blocks)
      end
      if not toc then blocks:insert(pandoc.RawBlock('latex', '\\tableofcontents')) end
      toc = true
    else
      blocks:insert(block)
    end
  end
  doc.blocks = blocks
  doc = doc:walk({
    Div = function(div) return div.content end,
    Span = function(span)
      if #span.classes == 0 and span.identifier == '' or span.attributes['custom-style'] then return span.content end
    end,
    -- En LaTeX los párrafos vacíos no separan nada.
    Para = function(p) if stringify(p) == '' and #p.content:filter(function(e) return e.t ~= 'Space' and e.t ~= 'LineBreak' and e.t ~= 'SoftBreak' end) == 0 then return {} end end,
  })

  -- ¿Llevan los títulos el número escrito a mano?
  local heads, numbered, top = 0, 0, 9
  doc:walk({ Header = function(h)
    local text = plain_text(h)
    if text ~= '' then
      heads = heads + 1
      top = math.min(top, h.level)
      if text:match('^%d+[%d%.]*[%.%)%-]*%s+%S') then numbered = numbered + 1 end
    end
  end })
  doc = doc:walk({
    Header = function(h)
      local text = plain_text(h)
      if text == '' then return {} end
      own_id(h, { pandoc.Plain(h.content) })
      if numbered * 2 > heads then
        local start = text:match('^(%d+[%d%.]*[%.%)%-]*%s+)%S') or text:match('^(%u%.[%d%.]*%s+)%S') or text:match('^(%u%s%s+)%S')
        if start then h.content = drop(h.content, utf8.len(start)) end
      end
      -- Un título entero en negrita solo repite lo que ya hace LaTeX.
      if #h.content == 1 and h.content[1].t == 'Strong' then h.content = h.content[1].content end
      h.level = h.level - top + 1
      return h
    end,
    Image = image_size,
    Figure = function(fig)
      own_id(fig, fig.caption.long)
      fig.caption = { long = without_number(pandoc.List(fig.caption.long)) }
      return fig
    end,
    Table = function(tab)
      own_id(tab, tab.caption.long)
      tab.caption = { long = without_number(pandoc.List(tab.caption.long)) }
      return tab
    end,
  })
  doc.blocks = figures(doc.blocks)
  doc = doc:walk({ Str = signs })
  doc = doc:walk({ Math = function(math)
    if math.mathtype == 'InlineMath' then return pandoc.RawInline('latex', '$' .. math.text .. '$') end
    return pandoc.RawInline('latex', '\\[\n  ' .. math.text .. '\n\\]')
  end })

  -- Nombres que se entiendan: `fig:una-foto` en vez de `_Ref498572`.
  local wanted, names, taken = {}, {}, {}
  for id in pairs(used) do if alias[id] then wanted[alias[id]] = true end end
  local function rename(kind, text)
    return function(el)
      if not wanted[el.identifier] then el.identifier = '' return el end
      local plain = pandoc.text.lower(text(el))
      for from, to in pairs({ ['á'] = 'a', ['é'] = 'e', ['í'] = 'i', ['ó'] = 'o', ['ú'] = 'u', ['ü'] = 'u', ['ñ'] = 'n' }) do plain = plain:gsub(from, to) end
      plain = plain:gsub('[^%w]+', '-'):gsub('^%-+', ''):sub(1, 28):gsub('%-+$', '')
      local base = kind .. ':' .. (plain == '' and 'x' or plain)
      local name, n = base, 1
      while taken[name] do n = n + 1 name = base .. '-' .. n end
      taken[name] = true
      names[el.identifier] = name
      el.identifier = name
      return el
    end
  end
  local function caption(el) return el.caption.long[1] and plain_text(el.caption.long[1]) or '' end
  doc = doc:walk({ Header = rename('sec', plain_text), Figure = rename('fig', caption), Table = rename('tab', caption) })

  -- Enlaces dentro del documento: «Figura 3» pasa a ser «Figura \ref{…}», que se renumera sola.
  local places = {}
  doc:walk({ Span = function(span) if span.identifier ~= '' then places[span.identifier] = true end end })
  doc = doc:walk({ Link = function(link)
    local id = link.target:match('^#(.*)$')
    if not id then return nil end
    local name = names[alias[id]]
    if name then
      local before = plain_text(link):match('^(.-)%u?%d*[%d%.]*$')
      if before and #before < #plain_text(link) and #before < 25 then
        return pandoc.RawInline('latex', (before:gsub('%s+$', '~')) .. '\\ref{' .. name .. '}')
      end
      link.target = '#' .. name
      return link
    end
    if not places[id] then return link.content end
  end })
  doc = doc:walk({ Span = function(span)
    if span.identifier ~= '' and (alias[span.identifier] or not used[span.identifier]) then return span.content end
  end })
  doc = doc:walk({ Table = simple_table })

  -- El idioma, por las palabras que más se repiten en cada uno.
  local text = ' ' .. pandoc.text.lower(stringify(doc.blocks)):gsub('%s+', '  ') .. ' '
  local function times(words)
    local count = 0
    for _, word in ipairs(words) do count = count + select(2, text:gsub(' ' .. word .. ' ', '')) end
    return count
  end
  doc.meta.english = times({ 'the', 'and', 'of', 'is', 'to', 'with' }) > times({ 'de', 'la', 'el', 'que', 'en', 'los', 'y' })

  local tables, graphics, strikeout, multirow = false, false, false, false
  local function line(command)
    return function(el)
      strikeout = true
      local out = pandoc.List({ pandoc.RawInline('latex', command .. '{') })
      out:extend(el.content)
      out:insert(pandoc.RawInline('latex', '}'))
      return out
    end
  end
  doc = doc:walk({ Strikeout = line('\\sout'), Underline = line('\\uline') })
  doc:walk({
    Table = function(tab) tables = true end,
    RawBlock = function(raw) if raw.text:match('tabular') then tables = true end end,
    Image = function() graphics = true end,
    Cell = function(cell) if cell.row_span > 1 then multirow = true end end,
  })
  for _, body in ipairs(doc.blocks) do
    if body.t == 'Table' then
      for _, part in ipairs(body.bodies) do
        for _, row in ipairs(part.body) do for _, cell in ipairs(row.cells) do if cell.row_span > 1 then multirow = true end end end
      end
    end
  end
  doc.meta.tables, doc.meta.graphics, doc.meta.strikeout, doc.meta.multirow = tables, graphics, strikeout, multirow
  return doc
end
