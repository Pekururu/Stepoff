//! Custom TeamSpeak 3 InfoFrame & Server Tree Tooltip HTML templates.
//!
//! Replaces TS3's hardcoded light-theme `color: blue` / `color: darkRed`
//! inline styles in `default/*.tpl` with Stepoff's active palette tokens.

use super::PaletteHex;

pub fn render_templates(p: &PaletteHex) -> [(&'static str, String); 5] {
    [
        ("serverinfo.tpl", render_serverinfo(p)),
        ("channelinfo.tpl", render_channelinfo(p)),
        ("clientinfo.tpl", render_clientinfo(p)),
        ("tree_tooltip_channel.tpl", render_tooltip_channel(p)),
        ("tree_tooltip_client.tpl", render_tooltip_client(p)),
    ]
}

fn render_serverinfo(_p: &PaletteHex) -> String {
    r#"<!-- Stepoff Companion Server InfoFrame Template -->
<div class="InfoFrame" title="<table><tr><td><b><nobr>%%TR_SERVER_CLIENTS_ONLINE%%:&nbsp;</nobr></b></td><td><nobr>%%SERVER_CLIENTS_ONLINE%% / %%SERVER_MAXCLIENTS%%</nobr></td></tr><tr><td><b><nobr>%%TR_SERVER_CLIENT_CONNECTIONS%%:&nbsp;</nobr></b></td><td><nobr>%%SERVER_CLIENT_CONNECTIONS%%</nobr></td></tr><tr><td colspan=2><hr /></td></tr><tr><td><b><nobr>%%TR_SERVER_VERSION%%:&nbsp;</nobr></b></td><td><nobr>%%SERVER_VERSION%%</nobr></td></tr></table>">

  <div class="InfoFrame_Title" dir="LTR">
    %%SERVER_ICON_SCALED%%
    &nbsp;
    <a href="channelid://0" class="TextMessage_ServerLink">%%SERVER_NAME%%</a>
  </div>

  <br />

  <table class="InfoFrame_Table">
    <tr><td class="Label">%%TR_SERVER_NICKNAMES%%:</td><td>%%?SERVER_NICKNAMES%%</td></tr>
    <tr>
      <td class="Label">%%TR_SERVER_ADDRESS%%:</td>
      <td>%%SERVER_ADDRESS%%:%%?SERVER_PORT%%</td>
    </tr>
    <tr>
      <td class="Bottom Label">%%TR_SERVER_VERSION%%:</td>
      <td class="Bottom">%%SERVER_VERSION_SHORT%% %%SERVER_PLATFORM%%</td>
    </tr>
    <tr>
      <td class="Label">%%TR_SERVER_LICENSE%%:</td>
      <td>%%SERVER_LICENSE%%</td>
    </tr>
    <tr>
      <td class="Label">%%TR_SERVER_UPTIME%%:</td>
      <td>%%SERVER_UPTIME%%</td>
    </tr>
  </table>

  <br />

  <table class="InfoFrame_Table">
    <tr>
      <td class="Label">%%TR_SERVER_CLIENTS_ONLINE%%:</td>
      <td>%%SERVER_CLIENTS_ONLINE%% / %%SERVER_MAXCLIENTS%% %%?SERVER_NO_RESERVED_SLOTS%%</td>
      <td>%%SERVER_CLIENTS_ONLINE%% / %%SERVER_MAXCLIENTS%% (<span class="Important">-%%?SERVER_RESERVED_SLOTS%% reserved</span>)</td>
    </tr>
    <tr>
      <td class="Label">%%TR_SERVER_CHANNELS_ONLINE%%:</td>
      <td>%%SERVER_CHANNELS_ONLINE%%</td>
    </tr>
    %%?PLUGIN_INFO_DATA%%
  </table>

  <br />

  <table class="InfoFrame_Table">
    <tr><td>
      %%SERVER_REFRESH_ICON%%
      &nbsp;
      <a class="Inactive" href="%%?SERVER_REFRESH_INACTIVE%%">%%?TR_SERVER_REFRESH_INACTIVE%%</a>
      <a class="Active" href="%%?SERVER_REFRESH_ACTIVE%%">%%?TR_SERVER_REFRESH_ACTIVE%%</a>
    </td></tr>
  </table>

</div>
"#
    .to_owned()
}

fn render_channelinfo(_p: &PaletteHex) -> String {
    r#"<!-- Stepoff Companion Channel InfoFrame Template -->
<div class="InfoFrame" title="<table><tr><td><b><nobr>%%TR_CHANNEL_SUBSCRIPTION%%:&nbsp;</nobr></b></td><td><nobr>%%CHANNEL_SUBSCRIPTION%%</nobr></td></tr><tr><td><b><nobr>%%TR_CHANNEL_NEEDED_TALK_POWER%%:&nbsp;</nobr></b></td><td><nobr>%%CHANNEL_NEEDED_TALK_POWER%%</nobr></td></tr><tr><td colspan=2><hr /></td></tr><tr><td><b><nobr>%%TR_CHANNEL_CODEC_QUALITY%%:&nbsp;</nobr></b></td><td><nobr>%%CHANNEL_CODEC_QUALITY%% (%%TR_CHANNEL_CODEC_BITRATE%%: %%CHANNEL_CODEC_BITRATE%%/s)</nobr></td></tr><tr><td><b><nobr>%%TR_CHANNEL_VOICE_DATA_ENCRYPTED%%:&nbsp;</nobr></b></td><td><nobr>%%CHANNEL_VOICE_DATA_ENCRYPTED%%</nobr></td></tr></table>">

  <div class="InfoFrame_Title" dir="LTR">
    %%CHANNEL_ICON_SCALED%%
    &nbsp;
    <a href="channelid://%%CHANNEL_ID%%" class="TextMessage_ChannelLink">%%CHANNEL_NAME%%</a>
  </div>

  <br />

  <table class="InfoFrame_Table">
    <tr><td class="Label">%%?TR_CHANNEL_TOPIC%%:</td><td>%%?CHANNEL_TOPIC%%</td></tr>
    <tr><td class="Label">%%TR_CHANNEL_CODEC%%:</td><td>%%CHANNEL_CODEC%%</td></tr>
    <tr><td class="Label">%%?TR_CHANNEL_FLAGS%%:</td><td class="Highlight">%%?CHANNEL_FLAGS%%</td></tr>
    <tr><td class="Label">%%?TR_TEMP_CHANNEL_TIME_TO_DELETE%%:</td><td class="Highlight">%%?TEMP_CHANNEL_TIME_TO_DELETE%%</td></tr>
    <tr><td class="Label">%%TR_CHANNEL_CLIENTS_COUNT%%:</td><td>%%CHANNEL_CLIENTS_COUNT%% / %%CHANNEL_FLAG_MAXCLIENTS%%</td></tr>
    <tr><td class="Label">%%?TR_CHANNEL_MODERATED%%:</td><td class="Important">%%CHANNEL_MODERATED_ICON%%&nbsp;&nbsp;%%TR_YES%%</td></tr>
    %%?PLUGIN_INFO_DATA%%
  </table>

  <br />

  <table class="InfoFrame_Table" width="100%">
    <tr><td class="Label">%%?TR_CHANNEL_DESCRIPTION%%:</td></tr>
    <tr><td><br />%%?CHANNEL_DESCRIPTION%%</td></tr>
  </table>

</div>
"#
    .to_owned()
}

fn render_clientinfo(_p: &PaletteHex) -> String {
    r#"<!-- Stepoff Companion Client InfoFrame Template -->
<div class="InfoFrame" title="<table><tr><td><b><nobr>%%TR_CLIENT_CREATED%%:&nbsp;</nobr></b></td><td><nobr>%%CLIENT_CREATED%%</nobr></td></tr><tr><td><b><nobr>%%TR_CLIENT_LASTCONNECTED%%:&nbsp;</nobr></b></td><td><nobr>%%CLIENT_LASTCONNECTED%%</nobr></td></tr><tr><td><b><nobr>%%TR_CLIENT_TOTALCONNECTIONS%%:&nbsp;</nobr></b></td><td><nobr>%%CLIENT_TOTALCONNECTIONS%%</nobr></td></tr><tr><td colspan=2><hr /></td></tr><tr><td><b><nobr>%%TR_CLIENT_VERSION%%:&nbsp;</nobr></b></td><td><nobr>%%CLIENT_VERSION%% %%CLIENT_VERSION_STATE%%</nobr></td></tr></table>">

  <div class="InfoFrame_Title" dir="LTR">
    %%?CLIENT_COUNTRY_IMAGE_SCALED%%
    <a href="client://%%CLIENT_ID%%/%%CLIENT_UNIQUE_ID%%~%%CLIENT_NAME_PERCENT_ENCODED%%" class="TextMessage_UserLink">
    &nbsp;%%CLIENT_NAME%%&nbsp;</a>
    <span class="InfoFrame_CustomNick" title="Custom Nickname">[%%?CLIENT_CUSTOM_NICK_NAME%%]</span>
  </div>

  <br />

  <table class="InfoFrame_Table">
    <tr>
      <td class="Bottom Label">%%TR_CLIENT_VERSION%%:</td>
      <td class="Bottom">%%CLIENT_VERSION_LONG%%</td>
    </tr>
    <tr><td class="Label">%%TR_CLIENT_CONNECTED_SINCE%%:</td><td>%%CLIENT_CONNECTED_SINCE%%</td></tr>
    <tr><td class="Label">%%?TR_CLIENT_DESCRIPTION%%:</td><td>%%?CLIENT_DESCRIPTION%%</td></tr>
    <tr><td class="Label">%%?TR_CLIENT_VOLUME_MODIFIER%%:</td><td class="Important">%%?CLIENT_VOLUME_MODIFIER%% dB</td></tr>
  </table>

  <br /><table class="InfoFrame_Table">%%?PLUGIN_INFO_DATA%%</table>

  %%??CLIENT_FLAG_BADGES%%<table class="InfoFrame_Table">
  %%??CLIENT_FLAG_BADGES%%  <tr>
  %%??CLIENT_FLAG_BADGES%%    <td colspan="%%CLIENT_FLAG_BADGES%%" class="Label Space-Top">%%TR_CLIENT_BADGE_SHOWCASE%%:</td>
  %%??CLIENT_FLAG_BADGES%%  </tr>
  %%??CLIENT_FLAG_BADGES%%  <tr>
  %%??CLIENT_FLAG_BADGES%%    <td class="Badge" title="<b>%%CLIENT_BADGE_NAME%%</b><br />%%CLIENT_BADGE_DESCRIPTION%%">%%CLIENT_BADGE_ICON_LARGE%%</td>
  %%??CLIENT_FLAG_BADGES%%  </tr>
  %%??CLIENT_FLAG_BADGES%%</table>

  <table class="InfoFrame_Table Space-Bot">
    <tr><td class="Label Space-Top">%%TR_CLIENT_SERVER_GROUPS%%:</td></tr>
    <tr><td class="List">
      <table>
        <tr valign="middle"><td>%%CLIENT_SERVER_GROUP_ICON%%</td><td>%%CLIENT_SERVER_GROUP_NAME%%</td></tr>
      </table>
    </td></tr>
    <tr><td class="Label Space-Top">%%TR_CLIENT_CHANNEL_GROUP%%:</td></tr>
    <tr><td class="List">
      <table>
        <tr valign="middle"><td>%%CLIENT_CHANNEL_GROUP_ICON%%</td><td>%%CLIENT_CHANNEL_GROUP_NAME%%</td></tr>
      </table>
    </td></tr>
    <tr><td class="Important"><br />*** %%?TR_CLIENT_TALK_REQUEST_TIME%%</td></tr>
    <tr><td class="Important">&nbsp;&nbsp;&nbsp;&nbsp;(%%?CLIENT_TALK_REQUEST_MSG%%)</td></tr>
  </table>

</div>
"#
    .to_owned()
}

fn render_tooltip_channel(p: &PaletteHex) -> String {
    format!(
        r#"<!-- Stepoff Companion Channel Tooltip Template -->
<style type="text/css">
table#info {{
    border-collapse: collapse;
    border-spacing: 0px;
}}
td {{
    padding: 1px 6px 1px 1px;
    white-space: nowrap;
    color: {text};
}}
td.label {{
    font-weight: bold;
    color: {secondary};
}}
.accent {{
    color: {accent};
    font-weight: bold;
}}
.danger {{
    color: #d66b65;
}}
</style>

<table id="info">
  <tr><td class="label">%%TR_CHANNEL_NAME%%:</td><td class="accent">%%CHANNEL_NAME%%</td></tr>
  <tr><td class="label">%%?TR_CHANNEL_TOPIC%%:</td><td>%%?CHANNEL_TOPIC%%</td></tr>
  <tr><td class="label">%%TR_CHANNEL_CODEC%%:</td><td>%%CHANNEL_CODEC%%</td></tr>
  <tr><td class="label">%%TR_CHANNEL_CODEC_QUALITY%%:</td><td>%%CHANNEL_CODEC_QUALITY%%</td></tr>
  <tr><td class="label">%%?TR_CHANNEL_FLAGS%%:</td><td class="accent">%%?CHANNEL_FLAGS%%</td></tr>
  <tr><td class="label">%%?TR_CHANNEL_CLIENTS_COUNT%%:</td><td>%%?CHANNEL_CLIENTS_COUNT%% / %%CHANNEL_FLAG_MAXCLIENTS%%</td></tr>
  <tr><td class="label">%%?TR_CHANNEL_NEEDED_TALK_POWER%%:</td><td class="danger">%%?CHANNEL_NEEDED_TALK_POWER%%</td></tr>
  <tr><td class="label">%%TR_CHANNEL_SUBSCRIPTION%%:</td><td>%%CHANNEL_SUBSCRIPTION%%</td></tr>
  <tr><td class="label">%%TR_CHANNEL_VOICE_DATA_ENCRYPTED%%:</td><td>%%CHANNEL_VOICE_DATA_ENCRYPTED%%</td></tr>
  %%?PLUGIN_INFO_DATA%%
</table>

<p style="margin-top: 4px; color: #d66b65;">%%?TEMP_CHANNEL_TIME_TO_DELETE%%</p>
"#,
        text = p.text,
        secondary = p.secondary,
        accent = p.accent,
    )
}

fn render_tooltip_client(p: &PaletteHex) -> String {
    format!(
        r#"<!-- Stepoff Companion Client Tooltip Template -->
<style type="text/css">
table {{
    border-collapse: collapse;
    border-spacing: 0px;
}}
td {{
    padding: 1px 6px 1px 1px;
    white-space: nowrap;
    color: {text};
}}
td.noborder {{
    padding: 0px;
}}
td.label {{
    font-weight: bold;
    color: {secondary};
}}
td.avatar {{
    padding: 0px 10px 0px 0px;
}}
.accent {{
    color: {accent};
    font-weight: bold;
}}
.muted {{
    color: {muted};
}}
</style>

<table>
<tr>
<td class="noborder avatar">%%?CLIENT_AVATAR%%</td>
<td class="noborder">
<table width="300">
<tr>
    <td class="label">%%TR_CLIENT_NAME%%:</td>
    <td>
        <img src="%%?CLIENT_COUNTRY_IMAGE%%" alt="" />&nbsp;&nbsp;
        <span class="accent">%%CLIENT_NAME%%</span>
        &nbsp;<span class="muted">[%%?CLIENT_CUSTOM_NICK_NAME%%]</span>
    </td>
</tr>
<tr><td class="label">%%TR_CLIENT_DESCRIPTION%%:</td><td>%%?CLIENT_DESCRIPTION%%</td></tr>
<tr>
    <td class="label">%%TR_CLIENT_CONNECTED_SINCE%%:</td>
    <td>%%CLIENT_CONNECTED_SINCE%%</td>
</tr>
</table>
</td></tr>
</table>
"#,
        text = p.text,
        secondary = p.secondary,
        accent = p.accent,
        muted = p.muted,
    )
}
