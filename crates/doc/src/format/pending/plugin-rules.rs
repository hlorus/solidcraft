//! A design can keep plugin rules (`plugin_rules`): per plugin id and rule type, its named rules
//! (each a map from field to value, a number's value an expression), the active rule's name, and
//! which fields are numbers with their units. The active rules' numbers are read-only parameters
//! (`<plugin>_<type>_<field>`). An older design has none and needs no step. The last release warns
//! about the newer format number and drops the field it doesn't know: the design's own features
//! that read a rule's parameter fail to evaluate there, and saving it from there loses the rules.
