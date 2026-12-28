-- Delante de esto, la app escribe: images, missing_image, toc_title, toc_note, references_title, chapters, titled y spanish.

local stringify = pandoc.utils.stringify
local PAGE = pandoc.RawBlock('openxml', '<w:p><w:r><w:br w:type="page"/></w:r></w:p>')

local function escape(text)
  return (text:gsub('&', '&amp;'):gsub('<', '&lt;'):gsub('>', '&gt;'))
end

local function styled(name, blocks)
  return pandoc.Div(blocks, pandoc.Attr('', {}, { ['custom-style'] = name }))
end

local function mark(block)
  if block.t ~= 'Para' and block.t ~= 'Plain' then return nil end
  return stringify(block):match('^PMK%u+$')
end

-- Lo que se ve hasta que Word calcula las páginas.
local function toc(headers)
  local out = pandoc.List({ styled('TOC Heading', { pandoc.Para(toc_title) }) })
  local function field(kind) return '<w:r><w:fldChar w:fldCharType="' .. kind .. '"' .. (kind == 'begin' and ' w:dirty="true"' or '') .. '/></w:r>' end
  local first = field('begin') .. '<w:r><w:instrText xml:space="preserve">TOC \\o "1-3" \\h \\z \\u</w:instrText></w:r>' .. field('separate')
  local xml = ''
  if #headers == 0 then headers = pandoc.List({ { 1, toc_note } }) end
  for i, h in ipairs(headers) do
    xml = xml .. '<w:p><w:pPr><w:pStyle w:val="TOC' .. h[1] .. '"/></w:pPr>' .. (i == 1 and first or '')
      .. '<w:r><w:t xml:space="preserve">' .. escape(h[2]) .. '</w:t></w:r>' .. (i == #headers and field('end') or '') .. '</w:p>'
  end
  out:insert(pandoc.RawBlock('openxml', xml))
  return out
end

local function picture(img)
  -- Pandoc añade la extensión por su cuenta.
  local found = images[img.src] or images[(img.src:gsub('%.%w+$', ''))]
  if not found then return pandoc.Strong({ pandoc.Str('[' .. missing_image .. (img.src:match('^pmk') and '' or ': ' .. img.src) .. ']') }) end
  img.src = found[1]
  if found[2] and not img.attributes.width and not img.attributes.height then
    img.attributes.width = string.format('%.2fin', math.min(found[2], 6.3))
  end
  img.title = ''
  return img
end

-- Lo centrado. Una línea sola en negrita es el título.
local function cover(blocks, style)
  local out = pandoc.List()
  for _, p in ipairs(blocks) do
    if (p.t == 'Para' or p.t == 'Plain') and #p.content == 1 and p.content[1].t == 'Strong' then
      out:insert(styled('Title', { pandoc.Para(p.content[1].content) }))
    elseif p.t == 'Para' or p.t == 'Plain' then
      out:insert(styled(style, { p }))
    else
      out:insert(p)
    end
  end
  return out
end

-- `\\hfill` empuja a la derecha: un tabulador. Y una línea partida a mano no se justifica.
local function paragraph(p)
  local broken = false
  p = p:walk({
    Str = function(s)
      local before, after = s.text:match('^(.-)PMKTABULADOR(.*)$')
      if not before then return nil end
      broken = true
      return { pandoc.Str(before), pandoc.RawInline('openxml', '<w:r><w:tab/></w:r>'), pandoc.Str(after) }
    end,
    LineBreak = function() broken = true end,
  })
  return broken and styled('Suelto', { p }) or p
end

function Pandoc(doc)
  local headers = pandoc.List()
  doc:walk({ Header = function(h)
    if h.level <= 3 then headers:insert({ h.level, stringify(h) }) end
  end })

  local function blocks(list)
    local out = pandoc.List()
    local function page()
      -- Dos seguidos dejarían una hoja en blanco, y uno al principio también.
      if #out > 0 and out[#out] ~= PAGE then out:insert(PAGE) end
    end
    for _, block in ipairs(list) do
      local what = mark(block)
      if what == 'PMKPAGINA' then
        page()
      elseif what == 'PMKINDICE' then
        if chapters then page() end
        out:extend(toc(headers))
      elseif what == 'PMKREFERENCIAS' then
        if chapters then page() end
        out:insert(pandoc.Header(1, references_title))
        out:insert(pandoc.Div({}, pandoc.Attr('refs')))
      elseif block.t == 'Header' then
        if chapters and block.level == 1 then page() end
        out:insert(block)
      elseif block.t == 'Div' and block.classes:includes('titlepage') then
        out:extend(cover(block.content, 'Portada'))
        page()
      elseif block.t == 'Para' then
        out:insert(paragraph(block))
      elseif block.t == 'Div' and block.classes:includes('center') then
        out:extend(cover(block.content, 'Centrado'))
      elseif block.t == 'Div' and block.classes:includes('flushright') then
        out:extend(cover(block.content, 'Derecha'))
      elseif block.t == 'Div' and block.identifier ~= 'refs' and not block.attributes['custom-style'] then
        block.content = blocks(block.content)
        out:insert(block)
      else
        out:insert(block)
      end
    end
    while out[#out] == PAGE do out:remove(#out) end
    return out
  end
  doc.blocks = blocks(doc.blocks)
  if spanish then
    doc = doc:walk({ Emph = function(e) if stringify(e) == 'Proof.' then return pandoc.Emph('Demostración.') end end })
  end
  if not titled then
    doc.meta.title, doc.meta.author, doc.meta.date = nil, nil, nil
  end
  return doc:walk({ Image = picture })
end
