import { Client } from "../index.mjs";

const PING = { name: "ping", description: "Check that the bot is awake", options: [] };

const client = new Client();

function offer(server) {
  client.registerCommands(server, [PING]).catch(error => console.warn(`${server.name}: ${error.message}`));
}

client.on("ready", () => {
  console.log(`Signed in as ${client.user.name}`);
  for (const server of client.servers.values()) if (server.ready) offer(server);
});
client.on("serverReady", offer);

client.slashCommand("ping", message => message.reply("pong"));

client.on("messageCreate", message => {
  if (message.content.toLowerCase() === "hello") message.reply(`hi ${message.author}`);
});

client.on("error", console.error);

await client.login();
