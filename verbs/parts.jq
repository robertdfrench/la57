def subjects: {"ella":"él", "Ud":"él", "ellos":"Uds.", "ellas":"Uds."};
def pronouns: {"yo":"me", "tú":"te", "él":"se", "nosotros":"nos", "Uds.":"se"};

def part_schema($verb; $part; $extension):
  if $part == "conjugations" then
    del(.properties.examples) | .required -= ["examples"]
    | if $verb | endswith("se") then
        .properties += $extension.properties | .required += $extension.required
      else . end
  else
    .["$defs"] as $defs
    | {type:"object", properties:{examples:$defs.examples},
       required:["examples"], additionalProperties:false, "$defs":$defs}
    | del(.["$defs"].example.properties.blanked)
    | .["$defs"].example.required -= ["blanked"]
  end;

def require($condition; $message):
  if $condition then . else error($message) end;

# Check the JSON Schema keywords used by schema.json.
def check($schema; $defs; $path):
  if $schema["$ref"] then
    check($defs[$schema["$ref"] | split("/") | last]; $defs; $path)
  else
    require(type == $schema.type; "\($path): expected \($schema.type)")
    | if $schema.enum then
        . as $value | require($schema.enum | index($value); "\($path): unexpected value")
      else . end
    | if type == "object" then
        require(($schema.required - keys | length) == 0; "\($path): missing required keys")
        | require($schema.additionalProperties != false or (keys - ($schema.properties | keys) | length) == 0;
                  "\($path): unexpected keys")
        | . as $object
        | reduce ($schema.properties | keys[]) as $key (.;
            if has($key) then
              .[$key] = ($object[$key] | check($schema.properties[$key]; $defs; "\($path).\($key)"))
            else . end)
      elif type == "array" then
        require(length >= ($schema.minItems // 0) and length <= ($schema.maxItems // length);
                "\($path): wrong number of items")
        | to_entries | map(. as $item | .value | check($schema.items; $defs; "\($path)[\($item.key + 1)]"))
      elif type == "string" then
        require((gsub("^\\s+|\\s+$"; "") | length) >= ($schema.minLength // 0); "\($path): empty string")
      else . end
  end;

def one:
  require(length == 1; "expected exactly one JSON value") | .[0];

def check_approval:
  require(type == "object" and keys == ["approved", "reason"]
          and .approved == true and (.reason | type == "string" and test("\\S"));
          "review did not approve; see the verdict");

def check_table($verb):
  . as $table | ($verb | endswith("se")) as $pronominal
  | require(.infinitive == $verb; "expected infinitive \($verb)")
  | reduce (["gerund", "participle"][]) as $part (.;
      require($table.conjugations[$part] | test("^\\p{L}+$"); "\($part): expected a bare form"))
  | reduce (["indicative", "subjunctive"][] as $mood
            | $table.conjugations[$mood] | to_entries[]
            | .key as $tense | .value | to_entries[]
            | {mood:$mood, tense:$tense, subject:.key, form:.value}) as $row (.;
      (if $pronominal then pronouns[$row.subject] + " " else "" end) as $prefix
      | require($row.form | test("^" + $prefix + "\\p{L}+$");
                "\($row.mood).\($row.tense), \($row.subject): invalid form \($row.form)"))
  | reduce (($table.pronominal_gerunds // {}) | to_entries[]) as $row (.;
      require($row.value | test("^\\p{L}+" + pronouns[$row.key] + "$");
              "gerund, \($row.key): invalid pronominal form \($row.value)"));

def answers($part):
  if $part == "gerundo" and .pronominal_gerunds then .pronominal_gerunds
  elif $part == "gerundo" or $part == "participle" then
    .conjugations[if $part == "gerundo" then "gerund" else $part end] as $form
    | pronouns | map_values($form)
  else .conjugations | getpath($part | split(".")) end;

def blank_examples($forms):
  .examples | to_entries | map(
    (.key + 1) as $number | .value
    | (.subject as $subject | subjects[$subject] // $subject) as $person
    | $forms[$person] as $form
    | require($form | type == "string" and test("^\\p{L}+( \\p{L}+)?$");
              "example \($number): invalid expected form for \(.subject)")
    | .full as $full
    | [$full | match($form; "gi")
       | .offset as $start | (.offset + .length) as $end
       | select(($start == 0 or ($full[$start - 1:$start] | test("[\\p{L}\\p{M}\\p{N}_]") | not))
                and ($full[$end:$end + 1] | test("[\\p{L}\\p{M}\\p{N}_]") | not))] as $matches
    | require(($matches | length) == 1 and (.full | contains("____") | not);
              "example \($number): expected exactly one occurrence of \($form)")
    | $matches[0] as $match
    | .blanked = (.full[:$match.offset] + "____" + .full[$match.offset + $match.length:]));
